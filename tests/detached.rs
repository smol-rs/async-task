use std::future::Future;
use std::marker::PhantomPinned;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};

#[derive(Default)]
struct Counts {
    polls: AtomicUsize,
    drops: AtomicUsize,
}

struct Pending {
    counts: Arc<Counts>,
    _pin: PhantomPinned,
}

impl Pending {
    fn new(counts: &Arc<Counts>) -> Self {
        Self {
            counts: counts.clone(),
            _pin: PhantomPinned,
        }
    }
}

impl Future for Pending {
    type Output = ();

    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<()> {
        self.counts.polls.fetch_add(1, Ordering::SeqCst);
        Poll::Pending
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.counts.drops.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn detached_pending_queues_cleanup() {
    for poll_before_detatch in [false, true] {
        for run_cleanup in [false, true] {
            let counts = Arc::new(Counts::default());
            let (sender, receiver) = flume::unbounded();
            let (runnable, mut task) = async_task::spawn(Pending::new(&counts), move |runnable| {
                sender.send(runnable).unwrap();
            });

            if poll_before_detatch {
                let waker = runnable.waker();
                assert!(Pin::new(&mut task)
                    .poll(&mut Context::from_waker(&waker))
                    .is_pending());
                drop(waker);
            }
            task.detach();
            assert!(!runnable.run());
            assert_eq!(counts.polls.load(Ordering::SeqCst), 1);
            assert_eq!(counts.drops.load(Ordering::SeqCst), 0);
            assert_eq!(receiver.len(), 1);

            let runnable = receiver.try_recv().unwrap();
            assert!(runnable.is_cancelled());
            if run_cleanup {
                assert!(!runnable.run());
            } else {
                drop(runnable);
            }
            assert_eq!(counts.polls.load(Ordering::SeqCst), 1);
            assert_eq!(counts.drops.load(Ordering::SeqCst), 1);
            assert!(receiver.is_empty());
        }
    }
}

#[test]
fn detach_when_schedule_panics() {
    let counts = Arc::new(Counts::default());
    let (sender, receiver) = flume::unbounded();
    let (runnable, task) = async_task::spawn(Pending::new(&counts), move |runnable| {
        sender.send(runnable).unwrap();
        panic!("schedule panicked");
    });

    assert!(!runnable.run());
    assert!(std::panic::catch_unwind(|| task.detach()).is_err());

    let cleanup = receiver.try_recv().unwrap();
    assert!(cleanup.is_cancelled());
    assert_eq!(counts.drops.load(Ordering::SeqCst), 0);
    drop(cleanup);
    assert_eq!(counts.drops.load(Ordering::SeqCst), 1);
    assert!(receiver.is_disconnected());
}
