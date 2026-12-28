use crate::tasks::{Job, Tasks};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{Notify, OwnedMutexGuard},
    time::Instant,
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Priority {
    Interactive,
    Upcoming,
    Automatic,
}

type Ticket = (Priority, u64);

#[derive(Default)]
struct Queue {
    next: u64,
    waiting: BTreeSet<Ticket>,
    active: Option<Ticket>,
    cooldown: Option<Instant>,
}

#[derive(Clone, Default)]
pub(crate) struct Scheduler {
    queue: Arc<Mutex<Queue>>,
    changed: Arc<Notify>,
    playback: Arc<tokio::sync::Mutex<()>>,
    #[cfg(test)]
    playback_count: Arc<std::sync::atomic::AtomicUsize>,
}

pub(crate) struct PlaybackPermit {
    _slot: OwnedMutexGuard<()>,
    _job: Job,
}

pub(crate) struct Permit {
    scheduler: Scheduler,
    ticket: Ticket,
    job: Job,
}

impl Scheduler {
    pub async fn playback(&self, tasks: &Tasks) -> PlaybackPermit {
        let job = tasks.start("youtube.playback", "queued");
        let slot = self.playback.clone().lock_owned().await;
        #[cfg(target_os = "android")]
        super::android::wait_until_idle(true).await;
        job.status("running", None);
        #[cfg(test)]
        self.playback_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        PlaybackPermit {
            _slot: slot,
            _job: job,
        }
    }

    #[cfg(test)]
    pub fn playback_count(&self) -> usize {
        self.playback_count
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub async fn acquire(&self, tasks: &Tasks, kind: &'static str, priority: Priority) -> Permit {
        let job = tasks.start(kind, "queued");
        let ticket = {
            let mut queue = self.queue.lock().unwrap();
            queue.next += 1;
            let ticket = (priority, queue.next);
            queue.waiting.insert(ticket);
            ticket
        };
        let permit = Permit {
            scheduler: self.clone(),
            ticket,
            job,
        };
        permit.wait().await;
        permit
    }
}

impl Permit {
    async fn wait(&self) {
        loop {
            #[cfg(target_os = "android")]
            super::android::wait_until_idle(false).await;
            // Register before inspecting the queue so a concurrent release cannot be lost.
            let notified = self.scheduler.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let (granted, deadline) = {
                let mut queue = self.scheduler.queue.lock().unwrap();
                let deadline = queue.cooldown.filter(|until| {
                    self.ticket.0 == Priority::Automatic && *until > Instant::now()
                });
                let granted = queue.active.is_none()
                    && queue.waiting.first() == Some(&self.ticket)
                    && deadline.is_none();
                if granted {
                    queue.waiting.remove(&self.ticket);
                    queue.active = Some(self.ticket);
                }
                (granted, deadline)
            };
            if granted {
                self.job.status("running", None);
                return;
            }
            if let Some(until) = deadline {
                tokio::select! {
                    _ = notified => {},
                    _ = tokio::time::sleep_until(until) => {},
                }
            } else {
                notified.await;
            }
        }
    }

    /// Only call after consuming a response whose next offset can be validated.
    pub async fn checkpoint(&self) {
        {
            let mut queue = self.scheduler.queue.lock().unwrap();
            if !queue
                .waiting
                .first()
                .is_some_and(|next| next.0 < self.ticket.0)
            {
                return;
            }
            queue.active = None;
            queue.waiting.insert(self.ticket);
        }
        self.job.status("waiting", Some("higher_priority"));
        self.scheduler.changed.notify_waiters();
        self.wait().await;
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut queue = self.scheduler.queue.lock().unwrap();
        if queue.active == Some(self.ticket) {
            queue.active = None;
            if self.ticket.0 == Priority::Automatic {
                queue.cooldown = Some(Instant::now() + Duration::from_secs(5));
            }
        } else {
            queue.waiting.remove(&self.ticket);
        }
        drop(queue);
        self.scheduler.changed.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Priority::*;
    use futures_util::poll;

    #[tokio::test]
    async fn priority_then_fifo_and_cancelled_waiters_do_not_block_the_queue() {
        let scheduler = Scheduler::default();
        let tasks = Tasks::default();
        let active = scheduler.acquire(&tasks, "radio", Upcoming).await;
        let mut first = Box::pin(scheduler.acquire(&tasks, "search", Interactive));
        let mut second = Box::pin(scheduler.acquire(&tasks, "artist", Interactive));
        let mut cancelled = Box::pin(scheduler.acquire(&tasks, "cancelled", Interactive));
        assert!(poll!(&mut cancelled).is_pending());
        assert!(poll!(&mut first).is_pending());
        assert!(poll!(&mut second).is_pending());
        drop(cancelled);
        let playback = scheduler.playback(&tasks).await;
        let mut seek = Box::pin(scheduler.playback(&tasks));
        assert!(poll!(&mut seek).is_pending());
        drop(playback);
        drop(seek.await);
        drop(active);
        assert!(poll!(&mut second).is_pending());
        drop(first.await);
        drop(second.await);
    }

    #[tokio::test]
    async fn preemption_keeps_the_original_ticket_and_cooldown_only_applies_on_completion() {
        let scheduler = Scheduler::default();
        let tasks = Tasks::default();
        let transfer = scheduler.acquire(&tasks, "download", Automatic).await;
        let mut search = Box::pin(scheduler.acquire(&tasks, "search", Interactive));
        assert!(poll!(&mut search).is_pending());
        let mut resume = Box::pin(transfer.checkpoint());
        assert!(poll!(&mut resume).is_pending());
        let search = search.await;
        assert!(poll!(&mut resume).is_pending());
        drop(search);
        resume.await;
        drop(transfer);
        let mut next = Box::pin(scheduler.acquire(&tasks, "next", Automatic));
        assert!(poll!(&mut next).is_pending());
        drop(scheduler.acquire(&tasks, "search", Interactive).await);
        scheduler.queue.lock().unwrap().cooldown = None;
        scheduler.changed.notify_waiters();
        drop(next.await);
    }
}
