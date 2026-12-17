use crate::kernel::utils::sync::SpinMutex;
use crate::kernel::utils::timer;
use alloc::collections::VecDeque;
use core::future::Future;
use core::hint::spin_loop;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use x86_64::instructions::interrupts::{self, without_interrupts};

type Job = fn();

pub const WORK_BUDGET: usize = 8;
pub const SPIN_POLLS: u32 = 32_768;

static QUEUE: SpinMutex<VecDeque<Job>> = SpinMutex::new(VecDeque::new());

#[allow(dead_code)]
pub fn defer(job: Job) {
    without_interrupts(|| QUEUE.lock().push_back(job));
}

pub fn pending() -> usize {
    QUEUE.lock().len()
}

pub fn drain(limit: usize) -> usize {
    let mut done = 0;
    while done < limit {
        let Some(job) = QUEUE.lock().pop_front() else {
            break;
        };
        job();
        done += 1;
    }
    done
}

pub fn block_on<F: Future>(future: F) -> F::Output {
    let mut pinned = core::pin::pin!(future);
    let waker = Waker::noop();
    let mut context = Context::from_waker(&waker);
    let mut spins = 0;
    loop {
        match pinned.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => {
                if timer::ticks_recent() && interrupts::are_enabled() {
                    if spins < SPIN_POLLS {
                        spins += 1;
                        spin_loop();
                    } else {
                        x86_64::instructions::hlt();
                    }
                } else {
                    spin_loop();
                }
            }
        }
    }
}

pub struct WaitUntil<F> {
    deadline: u64,
    check: F,
}

pub fn wait_until<F: FnMut() -> Option<bool>>(ms: u64, check: F) -> WaitUntil<F> {
    WaitUntil {
        deadline: timer::deadline_ms(ms),
        check,
    }
}

impl<F: FnMut() -> Option<bool> + Unpin> Future for WaitUntil<F> {
    type Output = bool;

    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<bool> {
        let this = self.get_mut();
        if let Some(result) = (this.check)() {
            return Poll::Ready(result);
        }
        if timer::timeout_elapsed(this.deadline) {
            return Poll::Ready(false);
        }
        if !timer::has_time_source() {
            for _ in 0..timer::FALLBACK_SPINS {
                if let Some(result) = (this.check)() {
                    return Poll::Ready(result);
                }
                spin_loop();
            }
            return Poll::Ready(false);
        }
        Poll::Pending
    }
}
