use crate::tasks::{Job, Slot, Tasks};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::Notify, time::Instant};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Priority {
    Direct,
    Stream,
    Playback,
    Prebuffer,
    Interactive,
    Upcoming,
    Automatic,
}

impl Priority {
    fn slot(self) -> Slot {
        match self {
            Self::Direct | Self::Stream | Self::Playback | Self::Prebuffer => Slot::Playback,
            Self::Interactive => Slot::Explicit,
            Self::Upcoming | Self::Automatic => Slot::YoutubeAutomatic,
        }
    }
}

type Ticket = (Priority, u64);

#[derive(Clone, Copy)]
pub(crate) struct QueuePosition {
    ticket: Ticket,
    since: Instant,
}

impl QueuePosition {
    pub fn order(self, now: Instant) -> (Instant, Ticket) {
        // Overdue tickets go first, oldest first. Otherwise use priority and FIFO.
        let overdue = now.duration_since(self.since) >= Duration::from_secs(60);
        (if overdue { self.since } else { now }, self.ticket)
    }
}

// One YouTube slot. Only playback and explicit requests may share it.
#[derive(Default)]
enum YoutubeSlot {
    #[default]
    Idle,
    Single(Ticket),
    Shared {
        playback: Ticket,
        explicit: Ticket,
    },
}

impl YoutubeSlot {
    fn accepts(&self, group: Slot) -> bool {
        match self {
            Self::Idle => true,
            Self::Single(active) => matches!(
                (active.0.slot(), group),
                (Slot::Playback, Slot::Explicit) | (Slot::Explicit, Slot::Playback)
            ),
            Self::Shared { .. } => false,
        }
    }

    fn enter(&mut self, ticket: Ticket) {
        debug_assert!(self.accepts(ticket.0.slot()));
        *self = match *self {
            Self::Idle => Self::Single(ticket),
            Self::Single(active) if ticket.0.slot() == Slot::Playback => Self::Shared {
                playback: ticket,
                explicit: active,
            },
            Self::Single(active) => Self::Shared {
                playback: active,
                explicit: ticket,
            },
            Self::Shared { .. } => unreachable!("YouTube slot already full"),
        };
    }

    fn release(&mut self, ticket: Ticket) -> bool {
        *self = match *self {
            Self::Single(active) if active == ticket => Self::Idle,
            Self::Shared { playback, explicit } if playback == ticket => Self::Single(explicit),
            Self::Shared { playback, explicit } if explicit == ticket => Self::Single(playback),
            _ => return false,
        };
        true
    }
}

#[derive(Default)]
struct Queue {
    next: u64,
    waiting: BTreeMap<Ticket, Instant>,
    active: YoutubeSlot,
    cooldown: Option<Instant>,
    reservation: Option<Instant>,
    revision: u64,
    retry_after: Option<Instant>,
}

impl Queue {
    fn deadline(&self, priority: Priority, now: Instant) -> Option<Instant> {
        if matches!(priority, Priority::Interactive | Priority::Direct) {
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

    fn next_ticket(&self, slot: Slot, now: Instant) -> Option<Ticket> {
        if !self.active.accepts(slot) {
            return None;
        }
        let eligible =
            |ticket: Ticket| ticket.0.slot() == slot && self.deadline(ticket.0, now).is_none();
        // A newly polled automatic job must not overtake a woken foreground waiter.
        if slot == Slot::YoutubeAutomatic
            && self
                .waiting
                .keys()
                .any(|ticket| ticket.0.slot() != slot && self.deadline(ticket.0, now).is_none())
        {
            return None;
        }
        // Aging applies only within a priority group. It cannot override a playback reservation.
        self.waiting
            .iter()
            .filter(|(ticket, _)| eligible(**ticket))
            .min_by_key(|(ticket, since)| {
                QueuePosition {
                    ticket: **ticket,
                    since: **since,
                }
                .order(now)
            })
            .map(|(ticket, _)| *ticket)
    }
}

#[derive(Clone, Default)]
pub(crate) struct Scheduler {
    queue: Arc<Mutex<Queue>>,
    changed: Arc<Notify>,
    #[cfg(test)]
    playback_count: Arc<std::sync::atomic::AtomicUsize>,
}

pub(crate) struct Permit {
    scheduler: Scheduler,
    ticket: Ticket,
    job: Option<Job>,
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

    pub async fn stream_slot(&self, automatic: bool) -> Permit {
        let priority = if automatic {
            Priority::Stream
        } else {
            Priority::Direct
        };
        self.reserve(priority, None).await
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
        self.reserve(priority, Some(tasks.network(kind, priority.slot(), parent)))
            .await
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
            // Register before inspecting the queue so a concurrent release cannot be lost.
            let notified = self.scheduler.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let (granted, deadline, reserved, since) = {
                let mut queue = self.scheduler.queue.lock().unwrap();
                let deadline = queue.deadline(self.ticket.0, Instant::now());
                let slot = self.ticket.0.slot();
                let granted = queue.next_ticket(slot, Instant::now()) == Some(self.ticket);
                let since = queue.waiting[&self.ticket];
                if granted {
                    queue.waiting.remove(&self.ticket);
                    queue.active.enter(self.ticket);
                }
                (
                    granted,
                    deadline,
                    queue.reservation.is_some_and(|end| end > Instant::now()),
                    since,
                )
            };
            if granted {
                #[cfg(target_os = "android")]
                super::android::wait_until_idle(self.ticket.0.slot()).await;
                #[cfg(test)]
                if self.ticket.0 == Priority::Direct {
                    self.scheduler
                        .playback_count
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                self.status("running", None);
                return;
            }
            let reason = if reserved && self.ticket.0.slot() == Slot::YoutubeAutomatic {
                "playback_reservation"
            } else if deadline.is_some() {
                "cooldown"
            } else {
                "youtube_slot"
            };
            if let Some(job) = &self.job {
                job.waiting_for_youtube(
                    reason,
                    QueuePosition {
                        ticket: self.ticket,
                        since,
                    },
                );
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
            if !queue.reservation.is_some_and(|end| end > Instant::now())
                && !queue
                    .waiting
                    .keys()
                    .next()
                    .is_some_and(|next| next.0 < self.ticket.0)
            {
                return;
            }
            queue.active.release(self.ticket);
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
        if queue.active.release(self.ticket) {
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
        let search = (Upcoming, 2);
        queue.waiting.insert(download, now);
        queue.waiting.insert(search, now + Duration::from_secs(30));
        assert_eq!(
            queue.next_ticket(Slot::YoutubeAutomatic, now + Duration::from_secs(31)),
            Some(search)
        );
        let overdue = now + Duration::from_secs(60);
        assert_eq!(
            queue.next_ticket(Slot::YoutubeAutomatic, overdue),
            Some(download)
        );
        queue.cooldown = Some(overdue + Duration::from_secs(5));
        assert_eq!(queue.next_ticket(Slot::YoutubeAutomatic, overdue), None);
    }

    #[tokio::test]
    async fn playback_and_search_share_youtube_while_automatic_work_waits() {
        let scheduler = Scheduler::default();
        let tasks = Tasks::default();
        let playback = scheduler.stream_slot(false).await;
        let search = scheduler.acquire(&tasks, "search", Interactive).await;
        let mut artist = Box::pin(scheduler.acquire(&tasks, "artist", Interactive));
        let mut prepare = Box::pin(scheduler.acquire(&tasks, "prebuffer", Prebuffer));
        let mut download = Box::pin(scheduler.acquire(&tasks, "download", Automatic));
        assert!(poll!(&mut artist).is_pending());
        assert!(poll!(&mut prepare).is_pending());
        assert!(poll!(&mut download).is_pending());
        drop(search);
        scheduler.queue.lock().unwrap().cooldown = None;
        assert!(poll!(&mut download).is_pending());
        drop(artist.await);
        drop(playback);
        scheduler.queue.lock().unwrap().cooldown = None;
        let buffer = prepare.await;
        let mut seek = Box::pin(scheduler.stream_slot(false));
        assert!(poll!(&mut seek).is_pending());
        drop(buffer);
        drop(seek.await);
        scheduler.queue.lock().unwrap().cooldown = None;
        let transfer = download.await;
        let mut description = Box::pin(scheduler.acquire(&tasks, "youtube.video_text", Automatic));
        assert!(poll!(&mut description).is_pending());
        drop(transfer);
        scheduler.queue.lock().unwrap().cooldown = None;
        drop(description.await);
    }

    #[tokio::test]
    async fn direct_playback_waits_for_a_safe_checkpoint_and_auto_waits_for_both_users() {
        let scheduler = Scheduler::default();
        let tasks = Tasks::default();
        let transfer = scheduler.acquire(&tasks, "download", Automatic).await;
        let mut direct = Box::pin(scheduler.stream_slot(false));
        assert!(poll!(&mut direct).is_pending());
        let mut resume = Box::pin(transfer.checkpoint());
        assert!(poll!(&mut resume).is_pending());
        scheduler.queue.lock().unwrap().cooldown = None;
        assert!(poll!(&mut resume).is_pending());
        let search = scheduler.acquire(&tasks, "search", Interactive).await;
        let playback = direct.await;
        drop(playback);
        scheduler.queue.lock().unwrap().cooldown = None;
        assert!(poll!(&mut resume).is_pending());
        drop(search);
        scheduler.queue.lock().unwrap().cooldown = None;
        resume.await;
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
        let mut next = Box::pin(scheduler.acquire(&tasks, "playback", Playback));
        assert!(poll!(&mut next).is_pending());
        let stream = scheduler.stream_slot(true).await;
        scheduler.set_reservation(3, 0);
        assert!(poll!(&mut resume).is_pending());
        drop(stream);
        assert!(poll!(&mut resume).is_pending());
        {
            let mut queue = scheduler.queue.lock().unwrap();
            let delay = queue.cooldown.unwrap().duration_since(Instant::now());
            assert!(delay <= Duration::from_secs(12) && delay >= Duration::from_secs(9));
            queue.cooldown = None;
        }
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
        let mut stream = Box::pin(scheduler.stream_slot(true));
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
        let mut direct = Box::pin(scheduler.stream_slot(false));
        assert!(poll!(&mut direct).is_pending());
        drop(active);
        let playback = direct.await;
        let mut seek = Box::pin(scheduler.stream_slot(false));
        assert!(poll!(&mut seek).is_pending());
        drop(playback);
        drop(seek.await);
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
