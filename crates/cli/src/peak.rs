//! The most memory that a model takes while it works, to compare it with what was planned.

use crate::{doctor::gib, guard};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

/// Reading a card takes longer than this, because it starts a program each time.
const EVERY: Duration = Duration::from_millis(200);

type Reader = JoinHandle<Option<u64>>;

/// Looks at the memory until it is asked. What other programs take in the meantime is counted as well.
pub struct Watch {
    stop: Arc<AtomicBool>,
    /// For the cards and for the RAM. Empty after the end.
    readers: Option<[Reader; 2]>,
}

impl Watch {
    /// To be called before the model is loaded.
    pub fn start() -> Watch {
        let stop = Arc::new(AtomicBool::new(false));
        // What is in use on each card, or the RAM that is free, written so that more is more in use.
        let cards = most(&stop, backbone_probe::nvidia_memory_used);
        let ram = most(&stop, || Some(vec![u64::MAX - guard::free_ram()?]));
        Watch { stop, readers: Some([cards, ram]) }
    }

    /// The most that was taken since the start: on NVIDIA cards, and of the RAM.
    pub fn end(mut self) -> (Option<u64>, Option<u64>) {
        self.stop.store(true, Ordering::Relaxed);
        let [cards, ram] = self.readers.take().expect("it ends once");
        (cards.join().unwrap_or_default(), ram.join().unwrap_or_default())
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// How far the readings rise above the first ones, added up.
fn most(stop: &Arc<AtomicBool>, read: impl Fn() -> Option<Vec<u64>> + Send + 'static) -> Reader {
    let stop = stop.clone();
    // The first reading is taken here, before anything is loaded.
    let first = read();
    thread::spawn(move || {
        let first = first?;
        let mut highest = first.clone();
        while !stop.load(Ordering::Relaxed) {
            thread::sleep(EVERY);
            for (h, now) in highest.iter_mut().zip(read().unwrap_or_default()) {
                *h = now.max(*h);
            }
        }
        Some(highest.iter().zip(&first).map(|(h, f)| h - f).sum())
    })
}

/// A line for the report. `planned` is for the place where the model runs and for the RAM beside a card.
pub fn line(taken: (Option<u64>, Option<u64>), planned: (u64, u64), own_memory: bool) -> String {
    let amount = |b: Option<u64>| b.map_or("unknown".into(), gib);
    if !own_memory {
        return format!(
            "Most memory taken: {} of RAM (planned {}). Other programs count too\n",
            amount(taken.1),
            gib(planned.0)
        );
    }
    format!(
        "Most memory taken: {} on the card (planned {}), {} of RAM (planned {}). Other programs count too\n",
        amount(taken.0),
        gib(planned.0),
        amount(taken.1),
        gib(planned.1)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn the_highest_reading_counts_and_not_the_last() {
        let stop = Arc::new(AtomicBool::new(false));
        let readings = Mutex::new(vec![vec![4, 1], vec![9, 1], vec![3, 5], vec![2, 1]].into_iter());
        let end = stop.clone();
        let taken = most(&stop, move || {
            let next = readings.lock().unwrap().next();
            end.store(next.is_none(), Ordering::Relaxed);
            next
        });
        assert_eq!(taken.join().unwrap(), Some((9 - 4) + (5 - 1)));
        // No such card.
        assert_eq!(most(&stop, || None).join().unwrap(), None);
    }

    #[test]
    fn the_plan_stands_beside_what_was_taken() {
        let g = 1 << 30;
        assert_eq!(
            line((Some(9 * g), Some(2 * g)), (10 * g, 3 * g), true),
            "Most memory taken: 9.00 GiB on the card (planned 10.0 GiB), 2.00 GiB of RAM (planned 3.00 GiB). Other programs count too\n"
        );
        let shared = line((None, Some(5 * g)), (6 * g, 0), false);
        assert_eq!(
            shared,
            "Most memory taken: 5.00 GiB of RAM (planned 6.00 GiB). Other programs count too\n"
        );
    }
}
