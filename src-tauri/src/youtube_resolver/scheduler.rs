use crate::tasks::{Job, Tasks};
use std::{
    collections::BTreeMap,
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
    waiting: BTreeMap<Ticket, Instant>,
    active: Option<Ticket>,
    cooldown: Option<Instant>,
}

impl Queue {
    fn next_ticket(&self, now: Instant) -> Option<Ticket> {
        let eligible = |ticket: Ticket| {
            ticket.0 != Priority::Automatic || self.cooldown.is_none_or(|until| until <= now)
        };
        // Give the oldest overdue waiter one turn. A preempted transfer starts
        // waiting again at its next checkpoint, keeping its original FIFO ticket.
        self.waiting
            .iter()
            .filter(|(ticket, since)| {
                eligible(**ticket) && now.duration_since(**since) >= Duration::from_secs(60)
            })
            .min_by_key(|(_, since)| **since)
            .map(|(ticket, _)| *ticket)
            .or_else(|| {
                self.waiting
                    .keys()
                    .copied()
                    .find(|ticket| eligible(*ticket))
            })
    }
}

#[derive(Clone, Default)]
pub(crate) struct Scheduler {
    queue: Arc<Mutex<Queue>>,
    changed: Arc<Notify>,
    playback: Arc<tokio::sync::Mutex<()>>,
    #[cfg(test)]
    playback_count: Arc<std::sync::atomic::AtomicUsize>,
}

pub(crate) struct Permit {
    scheduler: Scheduler,
    ticket: Ticket,
    job: Option<Job>,
}

impl Scheduler {
    // The player owns the task across resolution, byte ranges and local playback.
    pub async fn playback(&self) -> OwnedMutexGuard<()> {
        let slot = self.playback.clone().lock_owned().await;
        #[cfg(target_os = "android")]
        super::android::wait_until_idle(true).await;
        #[cfg(test)]
        self.playback_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        slot
    }

    #[cfg(test)]
    pub fn playback_count(&self) -> usize {
        self.playback_count
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub async fn acquire(&self, tasks: &Tasks, kind: &'static str, priority: Priority) -> Permit {
        self.acquire_child(tasks, kind, priority, None).await
    }

    pub async fn acquire_child(
        &self,
        tasks: &Tasks,
        kind: &'static str,
        priority: Priority,
        parent: Option<u64>,
    ) -> Permit {
        self.reserve(priority, Some(tasks.start_child(kind, "queued", parent)))
            .await
    }

    pub async fn decoder_slot(&self) -> Permit {
        self.reserve(Priority::Upcoming, None).await
    }

    async fn reserve(&self, priority: Priority, job: Option<Job>) -> Permit {
        let ticket = {
            let mut queue = self.queue.lock().unwrap();
            queue.next += 1;
            let ticket = (priority, queue.next);
            queue.waiting.insert(ticket, Instant::now());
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
    fn status(&self, state: &'static str, reason: Option<&'static str>) {
        if let Some(job) = &self.job {
            job.status(state, reason);
        }
    }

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
                    && queue.next_ticket(Instant::now()) == Some(self.ticket)
                    && deadline.is_none();
                if granted {
                    queue.waiting.remove(&self.ticket);
                    queue.active = Some(self.ticket);
                }
                (granted, deadline)
            };
            if granted {
                self.status("running", None);
                return;
            }
            if let Some(until) = deadline {
                self.status("waiting", Some("cooldown"));
                tokio::select! {
                    _ = notified => {},
                    _ = tokio::time::sleep_until(until) => {},
                }
            } else {
                self.status("waiting", Some("youtube_slot"));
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
                .keys()
                .next()
                .is_some_and(|next| next.0 < self.ticket.0)
            {
                return;
            }
            queue.active = None;
            queue.waiting.insert(self.ticket, Instant::now());
        }
        self.status("waiting", Some("higher_priority"));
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

    #[test]
    fn aging_respects_cooldown_and_gives_an_overdue_transfer_a_turn() {
        let now = Instant::now();
        let mut queue = Queue::default();
        let download = (Automatic, 1);
        let search = (Interactive, 2);
        queue.waiting.insert(download, now);
        queue.waiting.insert(search, now + Duration::from_secs(30));
        assert_eq!(
            queue.next_ticket(now + Duration::from_secs(31)),
            Some(search)
        );
        let overdue = now + Duration::from_secs(60);
        assert_eq!(queue.next_ticket(overdue), Some(download));
        queue.cooldown = Some(overdue + Duration::from_secs(5));
        assert_eq!(queue.next_ticket(overdue), Some(search));
    }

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
        let playback = scheduler.playback().await;
        let mut seek = Box::pin(scheduler.playback());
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
