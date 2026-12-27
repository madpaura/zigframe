//! Keeps a recording going when Windows takes the screen away from it.
//!
//! The fast way of reading the screen ends whenever the desktop changes hands: a question from User Account Control,
//! the lock screen, another resolution, a program that goes full screen. In a virtual machine without a graphics
//! driver it can end every second. So a reader that ends is opened again. When the fast way does not come back
//! quickly the slow one, which needs no driver, fills in, and when the fast way keeps ending the slow one stays.
use crate::media::Res;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

/// Opens a reader. It may take long or never return, so the fast one is opened on its own thread.
pub type Opener<R> = Arc<dyn Fn() -> Res<R> + Send + Sync>;

/// How long to wait for the fast way before the slow one fills in.
const PATIENCE: Duration = Duration::from_millis(700);
/// The fast way is given up when it ends twice within this time.
const TWICE: Duration = Duration::from_secs(15);
/// Without any picture for this long, the recording ends.
const GIVE_UP: Duration = Duration::from_secs(120);

/// Tells the thread that opens the reader to stop when it is dropped.
struct Coming<R>(Receiver<Res<R>>, Arc<AtomicBool>);
impl<R> Drop for Coming<R> {
    fn drop(&mut self) {
        self.1.store(true, Relaxed);
    }
}

pub struct Steady<R> {
    fast: Option<Opener<R>>,
    slow: Opener<R>,
    /// The present reader, and whether it is the fast one.
    now: Option<(R, bool)>,
    /// A fast reader on its way.
    coming: Option<Coming<R>>,
    lost: Option<Instant>,
    last_try: Option<Instant>,
    ended: Option<Instant>,
    unfit: bool,
    say: fn(&str),
}
impl<R: Send + 'static> Steady<R> {
    pub fn open(fast: Option<Opener<R>>, slow: Opener<R>, say: fn(&str)) -> Res<Self> {
        let mut s = Steady { fast, slow, now: None, coming: None, lost: None, last_try: None, ended: None, unfit: false, say };
        s.call();
        if let Some(c) = &s.coming {
            // A computer that is slow to start its card still gets the fast way.
            match c.0.recv_timeout(Duration::from_secs(3)) {
                Ok(Ok(r)) => {
                    s.now = Some((r, true));
                    s.coming = None;
                }
                // What does not work at the start, such as an area across two screens, is not tried again.
                Ok(Err(_)) => (s.coming, s.fast) = (None, None),
                Err(_) => {}
            }
        }
        if s.now.is_none() {
            s.now = Some(((s.slow)()?, false));
            say("screen: reading it the slow way");
        }
        Ok(s)
    }
    /// Whether the fast way kept ending.
    pub fn gave_up_fast(&self) -> bool {
        self.unfit
    }
    /// Starts opening the fast way, again and again until it works or nobody waits for it.
    fn call(&mut self) {
        let Some(open) = self.fast.clone() else { return };
        let ((tx, rx), stop) = (channel(), Arc::new(AtomicBool::new(false)));
        self.coming = Some(Coming(rx, stop.clone()));
        let say = self.say;
        std::thread::spawn(move || {
            let start = Instant::now();
            let mut told = false;
            while !stop.load(Relaxed) {
                match open() {
                    Ok(r) => return drop(tx.send(Ok(r))),
                    Err(e) if !told => {
                        say(&format!("screen: the fast way does not open: {e}"));
                        let _ = tx.send(Err(e));
                    }
                    Err(_) => {}
                }
                told = true;
                std::thread::sleep(Duration::from_millis(if start.elapsed().as_secs() < 3 { 200 } else { 2000 }));
            }
        });
    }
    /// Reads with `f`. None while there is no reader: the last picture stays, and the caller asks again.
    pub fn read<T>(&mut self, f: impl FnOnce(&mut R) -> Res<T>) -> Res<Option<T>> {
        if let Some(c) = &self.coming {
            match c.0.try_recv() {
                Ok(Err(_)) => {}
                Ok(Ok(r)) => {
                    (self.say)("screen: the fast way is back");
                    self.now = Some((r, true));
                    self.coming = None;
                }
                Err(TryRecvError::Disconnected) => self.coming = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let Some((r, fast)) = &mut self.now else {
            let lost = *self.lost.get_or_insert_with(Instant::now);
            if lost.elapsed() > GIVE_UP {
                return Err("the screen could not be read any more".into());
            }
            let due = self.last_try.is_none_or(|t| t.elapsed() > Duration::from_millis(500));
            if due && (self.coming.is_none() || lost.elapsed() > PATIENCE) {
                self.last_try = Some(Instant::now());
                match (self.slow)() {
                    Ok(r) => {
                        (self.say)("screen: going on the slow way");
                        self.now = Some((r, false));
                    }
                    Err(e) => (self.say)(&format!("screen: the slow way does not open: {e}")),
                }
            } else {
                std::thread::sleep(Duration::from_millis(15));
            }
            return Ok(None);
        };
        let fast = *fast;
        match f(r) {
            Ok(t) => {
                self.lost = None;
                Ok(Some(t))
            }
            Err(e) => {
                (self.say)(&format!("screen: the {} way ended: {e}", if fast { "fast" } else { "slow" }));
                // Closed before the next one opens: Windows allows one fast reader per program and screen.
                self.now = None;
                self.lost.get_or_insert_with(Instant::now);
                if fast {
                    if self.ended.is_some_and(|t| t.elapsed() < TWICE) {
                        (self.say)("screen: the fast way keeps ending, so it is not used any more");
                        self.fast = None;
                        self.unfit = true;
                    }
                    self.ended = Some(Instant::now());
                    self.last_try = None;
                    self.call();
                }
                Ok(None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// Gives its name `left` times, then ends.
    struct Fake(&'static str, usize);
    fn read(r: &mut Fake) -> Res<&'static str> {
        std::thread::sleep(Duration::from_millis(1));
        r.1 = r.1.checked_sub(1).ok_or("access lost")?;
        Ok(r.0)
    }
    /// What was read until `n` pictures were there.
    fn take(s: &mut Steady<Fake>, n: usize) -> Vec<&'static str> {
        let (mut v, t) = (vec![], Instant::now());
        while v.len() < n && t.elapsed().as_secs() < 10 {
            v.extend(s.read(read).unwrap());
        }
        v
    }
    fn opener(f: impl Fn(usize) -> Res<Fake> + Send + Sync + 'static) -> Opener<Fake> {
        let n = AtomicUsize::new(0);
        Arc::new(move || f(n.fetch_add(1, Relaxed)))
    }

    #[test]
    fn one_interruption_goes_back_to_the_fast_way() {
        let fast = opener(|i| Ok(Fake("fast", if i == 0 { 5 } else { 1000 })));
        let mut s = Steady::open(Some(fast), opener(|_| Ok(Fake("slow", 1000))), |_| {}).unwrap();
        assert_eq!(take(&mut s, 50), ["fast"; 50]);
        assert!(!s.gave_up_fast());
    }
    #[test]
    fn a_fast_way_that_keeps_ending_gives_way() {
        let mut s = Steady::open(Some(opener(|_| Ok(Fake("fast", 5)))), opener(|_| Ok(Fake("slow", 1000))), |_| {}).unwrap();
        let v = take(&mut s, 100);
        assert_eq!((v.len(), v.iter().filter(|x| **x == "fast").count()), (100, 10));
        assert!(s.gave_up_fast());
    }
    #[test]
    fn the_slow_way_fills_in_and_may_end_too() {
        // The fast way is away for a while, as during a question from User Account Control.
        let t = Instant::now();
        let fast = opener(move |i| match i {
            0 => Ok(Fake("fast", 5)),
            _ if t.elapsed().as_millis() < 1500 => Err("access denied".into()),
            _ => Ok(Fake("fast", 100000)),
        });
        let mut s = Steady::open(Some(fast), opener(|_| Ok(Fake("slow", 20))), |_| {}).unwrap();
        let mut v = vec![];
        while t.elapsed().as_millis() < 2500 {
            v.extend(s.read(read).unwrap());
        }
        assert_eq!((v[0], v[5], v[v.len() - 1]), ("fast", "slow", "fast"));
        assert!(v.iter().filter(|x| **x == "slow").count() >= 20);
    }
    #[test]
    fn a_fast_way_that_hangs_does_not_block() {
        let fast = opener(|_| loop { std::thread::sleep(Duration::from_secs(60)) });
        let mut s = Steady::open(Some(fast), opener(|_| Ok(Fake("slow", 1000))), |_| {}).unwrap();
        assert_eq!(take(&mut s, 20), ["slow"; 20]);
    }
    #[test]
    fn without_a_fast_way_the_slow_one_starts_at_once() {
        let t = Instant::now();
        let mut s = Steady::open(Some(opener(|_| Err("not supported".into()))), opener(|_| Ok(Fake("slow", 1000))), |_| {}).unwrap();
        assert_eq!(take(&mut s, 20), ["slow"; 20]);
        assert!(t.elapsed().as_secs() < 1 && !s.gave_up_fast());
    }
}
