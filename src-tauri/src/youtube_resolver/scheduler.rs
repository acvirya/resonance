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
    Stream,
    Playback,
    Prebuffer,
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
    reservation: Option<Instant>,
    revision: u64,
    playback: usize,
    retry_after: Option<Instant>,
}

impl Queue {
    fn blocked(&self, priority: Priority, now: Instant) -> bool {
        matches!(priority, Priority::Automatic | Priority::Upcoming)
            && (self.playback > 0 || self.reservation.is_some_and(|end| end > now))
    }

    fn deadline(&self, priority: Priority, now: Instant) -> Option<Instant> {
        if priority == Priority::Interactive {
            return None;
        }
        let background = matches!(priority, Priority::Automatic | Priority::Upcoming);
        [
            self.retry_after,
            self.cooldown.filter(|_| priority != Priority::Stream),
            self.reservation.filter(|_| background),
        ]
        .into_iter()
        .flatten()
        .filter(|end| *end > now)
        .max()
    }

    fn cool_down(&mut self) {
        let delay = Duration::from_millis(10_000 + uuid::Uuid::new_v4().as_u128() as u64 % 2001);
        self.cooldown = Some(Instant::now() + delay);
    }

    fn next_ticket(&self, now: Instant) -> Option<Ticket> {
        let eligible =
            |ticket: Ticket| !self.blocked(ticket.0, now) && self.deadline(ticket.0, now).is_none();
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

pub(crate) struct PlaybackActivity(Scheduler);

impl Drop for PlaybackActivity {
    fn drop(&mut self) {
        let mut queue = self.0.queue.lock().unwrap();
        queue.playback -= 1;
        queue.cool_down();
        drop(queue);
        self.0.changed.notify_waiters();
    }
}

impl Scheduler {
    pub fn set_reservation(&self, revision: u64, seconds: u64) {
        let mut queue = self.queue.lock().unwrap();
        if revision <= queue.revision {
            return;
        }
        queue.revision = revision;
        // Bound the lease even if the WebView disappears without sending a release.
        queue.reservation =
            (seconds > 0).then(|| Instant::now() + Duration::from_secs(seconds.min(150)));
        drop(queue);
        self.changed.notify_waiters();
    }

    pub fn observe_response(&self, response: &reqwest::Response) {
        if response.status() != reqwest::StatusCode::TOO_MANY_REQUESTS {
            return;
        }
        let delay = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| {
                value
                    .parse::<u64>()
                    .ok()
                    .map(Duration::from_secs)
                    .or_else(|| {
                        httpdate::parse_http_date(value)
                            .ok()
                            .and_then(|date| date.duration_since(std::time::SystemTime::now()).ok())
                    })
            });
        let Some(until) = delay.and_then(|d| Instant::now().checked_add(d)) else {
            return;
        };
        let mut queue = self.queue.lock().unwrap();
        queue.retry_after = queue.retry_after.max(Some(until));
        drop(queue);
        self.changed.notify_waiters();
    }

    pub fn playback_activity(&self) -> PlaybackActivity {
        self.queue.lock().unwrap().playback += 1;
        PlaybackActivity(self.clone())
    }

    pub async fn playback_slot(&self) -> Permit {
        self.reserve(Priority::Playback, None).await
    }

    pub async fn stream_slot(&self) -> Permit {
        self.reserve(Priority::Stream, None).await
    }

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
        self.stream_slot().await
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
    pub fn observe_response(&self, response: &reqwest::Response) {
        self.scheduler.observe_response(response);
    }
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
            let (granted, deadline, reserved) = {
                let mut queue = self.scheduler.queue.lock().unwrap();
                let deadline = queue.deadline(self.ticket.0, Instant::now());
                let granted = queue.active.is_none()
                    && queue.next_ticket(Instant::now()) == Some(self.ticket)
                    && deadline.is_none();
                if granted {
                    queue.waiting.remove(&self.ticket);
                    queue.active = Some(self.ticket);
                }
                (
                    granted,
                    deadline,
                    queue.blocked(self.ticket.0, Instant::now()),
                )
            };
            if granted {
                self.status("running", None);
                return;
            }
            let reason = if reserved {
                "playback_reservation"
            } else if deadline.is_some() {
                "cooldown"
            } else {
                "youtube_slot"
            };
            self.status("waiting", Some(reason));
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
            if !queue.blocked(self.ticket.0, Instant::now())
                && !queue
                    .waiting
                    .keys()
                    .next()
                    .is_some_and(|next| next.0 < self.ticket.0)
            {
                return;
            }
            queue.active = None;
            queue.cool_down();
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
            queue.cool_down();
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
    async fn reservation_pauses_download_but_allows_search_and_stream_until_body_drops() {
        let scheduler = Scheduler::default();
        let tasks = Tasks::default();
        let transfer = scheduler.acquire(&tasks, "download", Automatic).await;
        scheduler.set_reservation(2, 30);
        scheduler.set_reservation(1, 0);
        let mut resume = Box::pin(transfer.checkpoint());
        assert!(poll!(&mut resume).is_pending());
        drop(scheduler.acquire(&tasks, "search", Interactive).await);
        let mut next = Box::pin(scheduler.playback_slot());
        assert!(poll!(&mut next).is_pending());
        let stream = scheduler.stream_slot().await;
        scheduler.set_reservation(3, 0);
        assert!(poll!(&mut resume).is_pending());
        drop(stream);
        assert!(poll!(&mut resume).is_pending());
        let mut queue = scheduler.queue.lock().unwrap();
        let delay = queue.cooldown.unwrap().duration_since(Instant::now());
        assert!(delay <= Duration::from_secs(12) && delay >= Duration::from_secs(9));
        queue.cooldown = None;
        drop(queue);
        scheduler.changed.notify_waiters();
        drop(next.await);
        scheduler.queue.lock().unwrap().cooldown = None;
        scheduler.changed.notify_waiters();
        resume.await;
    }

    #[tokio::test]
    async fn retry_after_blocks_automatic_work_but_not_explicit_search() {
        let scheduler = Scheduler::default();
        let response: reqwest::Response = axum::http::Response::builder()
            .status(429)
            .header("retry-after", "90")
            .body("")
            .unwrap()
            .into();
        scheduler.observe_response(&response);
        let tasks = Tasks::default();
        let mut stream = Box::pin(scheduler.stream_slot());
        let mut download = Box::pin(scheduler.acquire(&tasks, "download", Automatic));
        assert!(poll!(&mut stream).is_pending());
        assert!(poll!(&mut download).is_pending());
        drop(scheduler.acquire(&tasks, "search", Interactive).await);
        let queue = scheduler.queue.lock().unwrap();
        assert!(queue.retry_after.unwrap() > Instant::now() + Duration::from_secs(85));
        drop(queue);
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
        scheduler.queue.lock().unwrap().cooldown = None;
        scheduler.changed.notify_waiters();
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
