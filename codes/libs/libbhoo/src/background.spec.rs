use super::*;
use std::sync::{atomic::AtomicUsize, mpsc};

fn counting() -> (Waker, Arc<AtomicUsize>) {
    let count = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    let waker = Waker::new(move || {
        seen.fetch_add(1, Ordering::SeqCst);
    });
    (waker, count)
}

#[test]
fn messages_arrive_in_order_and_progress_does_not_pile_up() {
    let (waker, wakes) = counting();
    let (work, reporter) = Background::pair(waker.clone());
    for progress in 0..1000 {
        reporter.update(progress);
    }
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "one frame shows them all");
    assert_eq!((work.take(), work.take()), (Some(999), None));
    waker.answer();
    reporter.update(1);
    reporter.send(2);
    reporter.update(3);
    reporter.update(4);
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
    drop(reporter);
    assert!(!work.is_done(), "there is something left to take");
    let all: Vec<i32> = std::iter::from_fn(|| work.take()).collect();
    assert_eq!(all, [1, 2, 4]);
    assert!(work.is_done());
}

#[test]
fn finishing_wakes_the_window_too() {
    let (waker, wakes) = counting();
    let (work, reporter) = Background::<()>::pair(waker);
    drop(reporter);
    assert!(work.is_done());
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
}

#[test]
fn dropping_it_stops_the_work_and_lets_its_messages_go() {
    let (waker, wakes) = counting();
    let (stopped, was_stopped) = mpsc::channel();
    let message = Arc::new(());
    let held = Arc::clone(&message);
    let work = Background::start(waker, move |reporter| {
        while !reporter.is_cancelled() {
            std::thread::sleep(Duration::from_millis(1));
        }
        reporter.send(held);
        stopped.send(()).unwrap();
    });
    drop(work);
    was_stopped.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "nobody is waiting");
    assert_eq!(Arc::strong_count(&message), 1);
}

#[test]
fn work_that_panics_is_finished() {
    let work = Background::<u8>::start(Waker::default(), |reporter| {
        reporter.send(1);
        panic!("on purpose");
    });
    let end = Instant::now() + Duration::from_secs(10);
    work.wait(end);
    assert_eq!(work.take(), Some(1));
    work.wait(end);
    assert!(work.is_done());
}

/// A window can look at progress less often than it comes, and rests until then.
#[test]
fn progress_that_waits_to_be_taken_wakes_nobody_again() {
    let (waker, wakes) = counting();
    let (work, reporter) = Background::pair(waker.clone());
    for step in 0..10 {
        reporter.update(step);
        waker.answer();
    }
    assert_eq!((wakes.load(Ordering::SeqCst), work.take()), (1, Some(9)));
    reporter.update(10);
    waker.answer();
    reporter.send(11);
    assert_eq!(wakes.load(Ordering::SeqCst), 3);
}
