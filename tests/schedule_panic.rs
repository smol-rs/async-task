use std::future::Future;
use std::marker::PhantomPinned;
use std::panic::catch_unwind;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};

use async_task::{Runnable, Task};

struct Pending {
    drops: Arc<AtomicUsize>,
    _pin: PhantomPinned,
}

impl Pending {
    fn new(drops: &Arc<AtomicUsize>) -> Self {
        Self {
            drops: drops.clone(),
            _pin: PhantomPinned,
        }
    }
}

impl Future for Pending {
    type Output = ();

    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<()> {
        Poll::Pending
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

fn spawn() -> (
    Runnable,
    Task<()>,
    flume::Receiver<Runnable>,
    Arc<AtomicUsize>,
) {
    let drops = Arc::new(AtomicUsize::new(0));
    let (sender, receiver) = flume::unbounded();
    let (runnable, task) = async_task::spawn(Pending::new(&drops), move |runnable| {
        sender.send(runnable).unwrap();
        panic!("schedule panicked");
    });
    (runnable, task, receiver, drops)
}

#[test]
fn detach() {
    let (runnable, task, receiver, drops) = spawn();
    assert!(!runnable.run());
    assert!(std::panic::catch_unwind(|| task.detach()).is_err());

    let cleanup = receiver.try_recv().unwrap();
    assert!(cleanup.is_cancelled());
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    drop(cleanup);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert!(receiver.is_disconnected());
}

#[test]
fn drop_task() {
    let (runnable, task, receiver, drops) = spawn();
    runnable.run();

    assert!(catch_unwind(|| drop(task)).is_err());
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    drop(receiver.try_recv().unwrap());
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert!(receiver.is_disconnected());
}

#[test]
fn wake() {
    let (runnable, task, receiver, drops) = spawn();
    let waker = runnable.waker();
    runnable.run();

    assert!(catch_unwind(|| waker.wake()).is_err());
    drop(task);
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    drop(receiver.try_recv().unwrap());
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert!(receiver.is_disconnected());
}
