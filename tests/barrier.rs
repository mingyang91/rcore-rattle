//! Threads that meet: a barrier made of a mutex and a condition variable, used again and again, and a flag made of a mutex and a
//! semaphore. scripts/run-qemu.sh starts this as the initial process.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use core::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use user_lib::{
    condvar_create, condvar_signal, condvar_wait, exit, mutex_blocking_create, mutex_lock, mutex_unlock, semaphore_create, semaphore_down,
    semaphore_up, sleep_blocking, thread_create, waittid, yield_,
};

const THREADS: usize = 5;
const ROUNDS: usize = 40;

/// The mutexes, the condition variable and the semaphore, by their numbers.
const GATE: usize = 0;
const FLAG: usize = 1;
const OPEN: usize = 0;
const RAISED: usize = 0;

/// Changed only by a thread that has `GATE` or `FLAG`, in two steps, so that two threads inside at once would lose a change.
struct Guarded(AtomicUsize);
impl Guarded {
    fn get(&self) -> usize {
        self.0.load(SeqCst)
    }
    fn set(&self, value: usize) {
        yield_();
        self.0.store(value, SeqCst);
    }
}
/// How many have come to the barrier in this round, and how many rounds are over.
static HERE: Guarded = Guarded(AtomicUsize::new(0));
static ROUND: Guarded = Guarded(AtomicUsize::new(0));
static UP: Guarded = Guarded(AtomicUsize::new(0));

/// How far each thread has come.
static STEP: [AtomicUsize; THREADS] = [const { AtomicUsize::new(0) }; THREADS];

/// Waits until all threads have come here. The last one lets the others go on, with a signal each.
fn meet() {
    mutex_lock(GATE);
    let round = ROUND.get();
    HERE.set(HERE.get() + 1);
    if HERE.get() == THREADS {
        HERE.set(0);
        ROUND.set(round + 1);
        for _ in 1..THREADS {
            condvar_signal(OPEN);
        }
    } else {
        while ROUND.get() == round {
            condvar_wait(OPEN, GATE);
        }
    }
    mutex_unlock(GATE);
}

fn walks(me: usize) -> ! {
    for round in 1..=ROUNDS {
        STEP[me].store(round, SeqCst);
        if (me + round) % 7 == 0 {
            sleep_blocking(1);
        }
        meet();
        // Everybody has taken this step, and nobody more than the next.
        for step in &STEP {
            let step = step.load(SeqCst);
            assert!(step == round || step == round + 1);
        }
    }
    exit(me as i32)
}

fn watches(_: usize) -> ! {
    let mut looked = 0;
    loop {
        mutex_lock(FLAG);
        let up = UP.get();
        mutex_unlock(FLAG);
        if up == 1 {
            break;
        }
        looked += 1;
        semaphore_down(RAISED);
    }
    // Once in vain, and then no more, since the semaphore keeps it from looking all the time.
    exit(looked)
}

#[no_mangle]
fn main() -> i32 {
    assert_eq!(mutex_blocking_create() as usize, GATE);
    assert_eq!(mutex_blocking_create() as usize, FLAG);
    assert_eq!(condvar_create() as usize, OPEN);
    assert_eq!(semaphore_create(0) as usize, RAISED);

    for me in 0..THREADS {
        assert_eq!(thread_create(walks as usize, me), me as isize + 1);
    }
    for me in 0..THREADS {
        assert_eq!(waittid(me + 1), me as isize);
    }
    assert_eq!(ROUND.get(), ROUNDS);

    assert_eq!(thread_create(watches as usize, 0), 1);
    sleep_blocking(50);
    mutex_lock(FLAG);
    UP.set(1);
    semaphore_up(RAISED);
    mutex_unlock(FLAG);
    assert_eq!(waittid(1), 1);
    println!("barrier test passed!");
    0
}
