//! Worker thread that runs queued items at their due time, in due-time order.
//!
//! Dropping the presenter runs everything still queued at once, so no swapchain image is
//! left held by a frame that will never be shown.

use std::collections::BinaryHeap;
use std::cmp::Ordering;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const SPIN_WINDOW: Duration = Duration::from_micros(800);

struct Entry<T> {
    when: Instant,
    sequence: u64,
    item: T,
}

impl<T> PartialEq for Entry<T> {
    fn eq(&self, other: &Self) -> bool {
        self.when == other.when && self.sequence == other.sequence
    }
}
impl<T> Eq for Entry<T> {}
impl<T> PartialOrd for Entry<T> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl<T> Ord for Entry<T> {
    fn cmp(&self, other: &Self) -> Ordering {
        other.when.cmp(&self.when).then(other.sequence.cmp(&self.sequence))
    }
}

struct Queue<T> {
    entries: BinaryHeap<Entry<T>>,
    next_sequence: u64,
    stopping: bool,
    draining: bool,
    running: bool,
}

struct Shared<T> {
    queue: Mutex<Queue<T>>,
    wake: Condvar,
    idle: Condvar,
}

pub struct Presenter<T: Send + 'static> {
    shared: Arc<Shared<T>>,
    worker: Option<JoinHandle<()>>,
}

impl<T: Send + 'static> Presenter<T> {
    pub fn new(mut run: impl FnMut(T) + Send + 'static) -> Presenter<T> {
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue { entries: BinaryHeap::new(), next_sequence: 0, stopping: false, draining: false, running: false }),
            wake: Condvar::new(),
            idle: Condvar::new(),
        });
        let worker_shared = Arc::clone(&shared);
        let worker = std::thread::Builder::new()
            .name("deckfg-presenter".into())
            .spawn(move || loop {
                let mut queue = worker_shared.queue.lock().unwrap();
                let due = match queue.entries.peek() {
                    None if queue.stopping => return,
                    None => {
                        drop(worker_shared.wake.wait(queue).unwrap());
                        continue;
                    }
                    Some(entry) => entry.when,
                };
                let now = Instant::now();
                if queue.stopping || queue.draining || due <= now {
                    let entry = queue.entries.pop().unwrap();
                    queue.running = true;
                    drop(queue);
                    run(entry.item);
                    let mut queue = worker_shared.queue.lock().unwrap();
                    queue.running = false;
                    worker_shared.idle.notify_all();
                } else if due - now > SPIN_WINDOW {
                    drop(worker_shared.wake.wait_timeout(queue, due - now - SPIN_WINDOW).unwrap());
                } else {
                    drop(queue);
                    std::hint::spin_loop();
                }
            })
            .expect("spawn presenter thread");
        Presenter { shared, worker: Some(worker) }
    }

    pub fn schedule(&self, when: Instant, item: T) {
        let mut queue = self.shared.queue.lock().unwrap();
        let sequence = queue.next_sequence;
        queue.next_sequence += 1;
        queue.entries.push(Entry { when, sequence, item });
        self.shared.wake.notify_one();
    }

    /// Runs everything queued right now, without waiting for due times, and returns once the
    /// worker is idle or `timeout` has passed. Returns whether it went idle.
    pub fn flush(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut queue = self.shared.queue.lock().unwrap();
        queue.draining = true;
        self.shared.wake.notify_one();
        while !queue.entries.is_empty() || queue.running {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else { break };
            queue = self.shared.idle.wait_timeout(queue, remaining).unwrap().0;
        }
        queue.draining = false;
        queue.entries.is_empty() && !queue.running
    }
}

impl<T: Send + 'static> Drop for Presenter<T> {
    fn drop(&mut self) {
        self.shared.queue.lock().unwrap().stopping = true;
        self.shared.wake.notify_one();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn runs_in_due_order_not_insertion_order() {
        let (sender, receiver) = mpsc::channel();
        let presenter = Presenter::new(move |item: (u32, Instant)| sender.send(item).unwrap());
        let start = Instant::now();
        presenter.schedule(start + Duration::from_millis(40), (2, start));
        presenter.schedule(start + Duration::from_millis(10), (1, start));
        let first = receiver.recv_timeout(Duration::from_secs(1)).unwrap();
        let second = receiver.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!((first.0, second.0), (1, 2));
    }

    #[test]
    fn not_early_and_not_much_late() {
        let (sender, receiver) = mpsc::channel();
        let presenter = Presenter::new(move |_: ()| sender.send(Instant::now()).unwrap());
        let due = Instant::now() + Duration::from_millis(30);
        presenter.schedule(due, ());
        let ran = receiver.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(ran >= due);
        assert!(ran - due < Duration::from_millis(10));
    }

    #[test]
    fn equal_times_keep_insertion_order() {
        let (sender, receiver) = mpsc::channel();
        let presenter = Presenter::new(move |item: u32| sender.send(item).unwrap());
        let due = Instant::now() + Duration::from_millis(20);
        for item in 0..5 {
            presenter.schedule(due, item);
        }
        let order: Vec<u32> = (0..5).map(|_| receiver.recv_timeout(Duration::from_secs(1)).unwrap()).collect();
        assert_eq!(order, vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn flush_runs_pending_items_now_and_waits_for_them() {
        let (sender, receiver) = mpsc::channel();
        let presenter = Presenter::new(move |item: u32| {
            std::thread::sleep(Duration::from_millis(20));
            sender.send(item).unwrap();
        });
        let far = Instant::now() + Duration::from_secs(60);
        presenter.schedule(far, 1);
        presenter.schedule(far, 2);
        let started = Instant::now();
        assert!(presenter.flush(Duration::from_secs(2)));
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(receiver.try_iter().collect::<Vec<_>>(), vec![1, 2]);
        presenter.schedule(Instant::now() + Duration::from_millis(30), 3);
        assert!(receiver.recv_timeout(Duration::from_secs(1)).is_ok());
    }

    #[test]
    fn flush_gives_up_after_the_timeout() {
        let presenter = Presenter::new(move |_: u32| std::thread::sleep(Duration::from_millis(300)));
        presenter.schedule(Instant::now(), 1);
        std::thread::sleep(Duration::from_millis(30));
        assert!(!presenter.flush(Duration::from_millis(50)));
    }

    #[test]
    fn drop_flushes_pending_items_immediately() {
        let (sender, receiver) = mpsc::channel();
        let presenter = Presenter::new(move |item: u32| sender.send(item).unwrap());
        let far = Instant::now() + Duration::from_secs(60);
        presenter.schedule(far, 7);
        presenter.schedule(far, 8);
        let started = Instant::now();
        drop(presenter);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(receiver.try_iter().collect::<Vec<_>>(), vec![7, 8]);
    }
}
