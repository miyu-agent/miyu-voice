use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{Bounded, Got, one};

#[test]
fn a_full_queue_drops_the_oldest_and_counts_them() {
    let queue = Bounded::new(3, one);
    for n in 1..=5 {
        assert!(queue.send(n));
    }
    assert_eq!(queue.take_dropped(), 2);
    assert_eq!(queue.take_dropped(), 0);
    let got: Vec<Got<i32>> = (0..3).map(|_| queue.recv(Some(Duration::ZERO))).collect();
    assert_eq!(got, [Got::Item(3), Got::Item(4), Got::Item(5)]);
    assert_eq!(queue.recv(Some(Duration::ZERO)), Got::Timeout);
}

#[test]
fn weight_is_capped_but_the_newest_heavy_item_is_kept() {
    let queue: Bounded<Vec<f32>> = Bounded::new(10, Vec::len);
    for _ in 0..3 {
        queue.send(vec![0.0; 4]);
    }
    assert_eq!(queue.weight(), 8);
    assert_eq!(queue.take_dropped(), 1);
    queue.send(vec![0.0; 20]);
    assert_eq!(queue.weight(), 20);
    assert_eq!(queue.take_dropped(), 2);
    // 灌一万块：留着的不超过上限。
    let mut most = 0;
    for _ in 0..10_000 {
        queue.send(vec![0.0; 3]);
        most = most.max(queue.weight());
    }
    assert!(most <= 10, "{most}");
}

#[test]
fn closing_wakes_a_waiting_receiver_and_refuses_new_items() {
    let queue: Arc<Bounded<u8>> = Arc::new(Bounded::new(4, one));
    let waiting = Arc::clone(&queue);
    // 等着的那一个最多等 5 秒：关掉时要马上醒过来拿到「关了」，不是等到时限。
    let receiver = std::thread::spawn(move || waiting.recv(Some(Duration::from_secs(5))));
    std::thread::sleep(Duration::from_millis(50));
    let started = Instant::now();
    queue.close();
    assert_eq!(receiver.join().unwrap(), Got::Closed);
    assert!(started.elapsed() < Duration::from_secs(4));
    // 关了以后不收，剩下的也不交出去。
    assert!(!queue.send(3));
    assert_eq!(queue.recv(None), Got::Closed);
}

/// 关之前放进去的，关了以后不再交出去。
#[test]
fn items_left_at_close_are_not_handed_out() {
    let queue = Bounded::new(4, one);
    queue.send(1_u8);
    queue.close();
    assert_eq!(queue.recv(Some(Duration::ZERO)), Got::Closed);
}

#[test]
fn a_timed_wait_gives_up() {
    let queue: Bounded<u8> = Bounded::new(4, one);
    let started = Instant::now();
    assert_eq!(queue.recv(Some(Duration::from_millis(30))), Got::Timeout);
    assert!(started.elapsed() >= Duration::from_millis(30));
}

#[test]
fn retain_keeps_only_what_is_asked_for() {
    let queue = Bounded::new(10, one);
    for n in 1..=6 {
        queue.send(n);
    }
    queue.retain(|n| n % 2 == 0);
    assert_eq!(queue.weight(), 3);
    assert_eq!(queue.recv(Some(Duration::ZERO)), Got::Item(2));
}
