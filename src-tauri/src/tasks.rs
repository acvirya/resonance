use crate::youtube_resolver::scheduler::QueuePosition;
use serde::Serialize;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::Emitter;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialOrd, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Slot {
    Playback,
    Explicit,
    YoutubeAutomatic,
    Others,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Task {
    id: u64,
    slot: Option<Slot>,
    kind: &'static str,
    state: &'static str,
    reason: Option<&'static str>,
    percent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tracks_completed: Option<u64>,

    started_at: i64,
    parent_id: Option<u64>,
    last_wait: Option<&'static str>,
    wait_ms: u64,
    elapsed_ms: u64,
    #[serde(skip)]
    start: Instant,
    #[serde(skip)]
    waiting: Option<Instant>,
    #[serde(skip)]
    queue_ticket: Option<QueuePosition>,
}

impl Task {
    fn update_time(&mut self, now: Instant) {
        self.elapsed_ms = now.duration_since(self.start).as_millis() as u64;
        if let Some(since) = self.waiting.as_mut() {
            self.wait_ms += now.duration_since(*since).as_millis() as u64;
            *since = now;
        }
    }
}

#[derive(Default)]
struct State {
    revision: u64,
    next_id: u64,
    active: BTreeMap<u64, Task>,
    history: VecDeque<Task>,
}

#[derive(Serialize)]
pub struct Snapshot {
    revision: u64,
    active: Vec<Task>,
}

#[derive(Clone, Default)]
pub(crate) struct Tasks {
    state: Arc<Mutex<State>>,
    others: Arc<tokio::sync::Mutex<()>>,
    notify: Option<Arc<dyn Fn(u64) + Send + Sync>>,
}

pub(crate) fn begin<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    kind: &'static str,
) -> Option<Job> {
    use tauri::Manager;
    app.try_state::<Tasks>()
        .map(|tasks| tasks.start(kind, "running"))
}

pub(crate) struct OtherPermit {
    _job: Job,
    _guard: tokio::sync::OwnedMutexGuard<()>,
}

pub(crate) async fn other(app: &tauri::AppHandle, kind: &'static str) -> OtherPermit {
    use tauri::Manager;
    app.state::<Tasks>().other(kind, None).await
}

impl Tasks {
    pub async fn other(&self, kind: &'static str, parent: Option<u64>) -> OtherPermit {
        let job = self.network(kind, Slot::Others, parent);
        job.status("waiting", Some("others_slot"));
        let guard = self.others.clone().lock_owned().await;
        job.status("running", None);
        OtherPermit {
            _job: job,
            _guard: guard,
        }
    }

    pub fn for_app<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Self {
        Self {
            notify: Some(Arc::new(move |revision| {
                let _ = app.emit("tasks-changed", revision);
            })),
            ..Self::default()
        }
    }

    fn snapshot(&self) -> Snapshot {
        let state = self.state.lock().unwrap();
        let revision = state.revision;
        let mut active: Vec<_> = state.active.values().cloned().collect();
        drop(state);
        let now = Instant::now();
        for task in &mut active {
            task.update_time(now);
        }
        // Preserve FIFO for jobs outside the YouTube scheduler. A resumed transfer
        // keeps its original ticket even if its task ID predates other waiters.
        active.sort_by_key(|task| {
            let order = task.queue_ticket.map(|position| position.order(now.into()));
            (
                task.state != "running",
                task.waiting.is_some(),
                task.slot.filter(|_| task.waiting.is_some()),
                order,
                task.id,
            )
        });
        Snapshot { revision, active }
    }

    fn change<T>(&self, edit: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.state.lock().unwrap();
        let result = edit(&mut state);
        state.revision += 1;
        let revision = state.revision;
        drop(state);
        if let Some(notify) = &self.notify {
            notify(revision);
        }
        result
    }

    pub fn start(&self, kind: &'static str, initial: &'static str) -> Job {
        self.start_child(kind, initial, None)
    }

    fn start_child(
        &self,
        kind: &'static str,
        initial: &'static str,
        parent_id: Option<u64>,
    ) -> Job {
        self.register(kind, initial, parent_id, None)
    }

    pub fn network(&self, kind: &'static str, slot: Slot, parent_id: Option<u64>) -> Job {
        self.register(kind, "queued", parent_id, Some(slot))
    }

    fn register(
        &self,
        kind: &'static str,
        initial: &'static str,
        parent_id: Option<u64>,
        slot: Option<Slot>,
    ) -> Job {
        let id = self.change(|state| {
            let start = Instant::now();
            state.next_id += 1;
            let id = state.next_id;
            state.active.insert(
                id,
                Task {
                    id,
                    slot,
                    kind,
                    state: initial,
                    reason: None,
                    percent: None,
                    tracks_completed: None,

                    started_at: crate::persistence::now(),
                    parent_id,
                    last_wait: None,
                    wait_ms: 0,
                    elapsed_ms: 0,
                    start,
                    waiting: (initial != "running").then_some(start),
                    queue_ticket: None,
                },
            );
            id
        });
        Job {
            id,
            tasks: self.clone(),
            updated: Mutex::new(Instant::now()),
        }
    }
}

pub(crate) struct Job {
    id: u64,
    tasks: Tasks,
    updated: Mutex<Instant>,
}

impl Job {
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn result(&self, success: bool) {
        self.status(if success { "completed" } else { "failed" }, None);
    }

    pub fn status(&self, status: &'static str, reason: Option<&'static str>) {
        self.set_status(status, reason, None);
    }

    pub fn waiting_for_youtube(&self, reason: &'static str, position: QueuePosition) {
        self.set_status("waiting", Some(reason), Some(position));
    }

    fn set_status(
        &self,
        status: &'static str,
        reason: Option<&'static str>,
        ticket: Option<QueuePosition>,
    ) {
        self.tasks.change(|state| {
            let task = state.active.get_mut(&self.id).unwrap();

            let now = Instant::now();
            task.update_time(now);
            task.waiting = matches!(status, "queued" | "waiting").then_some(now);
            if task.waiting.is_some() && reason.is_some() {
                task.last_wait = reason;
            }
            task.queue_ticket = ticket;
            task.state = status;
            task.reason = reason;
        });
    }

    #[cfg(any(target_os = "windows", target_os = "linux"))]
    pub fn track_completed(&self) {
        self.tasks.change(|state| {
            let task = state.active.get_mut(&self.id).unwrap();
            *task.tracks_completed.get_or_insert(0) += 1;
        });
    }

    pub fn progress(&self, percent: f64) {
        let mut last = self.updated.lock().unwrap();
        if last.elapsed() < Duration::from_millis(200) {
            return;
        }
        *last = Instant::now();
        drop(last);
        self.tasks.change(|state| {
            state.active.get_mut(&self.id).unwrap().percent = Some(percent.clamp(0., 100.));
        });
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.tasks.change(|state| {
            let mut task = state.active.remove(&self.id).unwrap();
            task.update_time(Instant::now());
            if !matches!(task.state, "completed" | "failed" | "cancelled") {
                task.state = if task.waiting.is_some() {
                    "cancelled"
                } else {
                    "ended"
                };
            }
            if state.history.len() == 200 {
                state.history.pop_front();
            }
            state.history.push_back(task);
        });
    }
}

#[tauri::command]
pub(crate) fn task_snapshot(tasks: tauri::State<'_, Tasks>) -> Snapshot {
    tasks.snapshot()
}

#[tauri::command]
pub(crate) fn task_history(tasks: tauri::State<'_, Tasks>) -> Vec<Task> {
    tasks
        .state
        .lock()
        .unwrap()
        .history
        .iter()
        .rev()
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn description_shares_download_slot_but_ai_runs_independently() {
        use crate::youtube_resolver::{YoutubeResolver, scheduler::Priority};
        let resolver = YoutubeResolver::new(Default::default());
        let tasks = &resolver.tasks;
        let parent = tasks.start("metadata.extract", "running");
        let download = resolver
            .youtube("youtube.download", Priority::Automatic)
            .await;
        let metadata = resolver.clone();
        let mut description = Box::pin(metadata.video_text("abcdefghijk", Some(parent.id())));
        assert!(futures_util::poll!(&mut description).is_pending());
        let ai = metadata
            .tasks
            .other("openai.extract", Some(parent.id()))
            .await;
        let mut drive = Box::pin(tasks.other("drive.read", None));
        assert!(futures_util::poll!(&mut drive).is_pending());
        let snapshot = tasks.snapshot();
        let description_task = snapshot
            .active
            .iter()
            .find(|task| task.kind == "youtube.video_text")
            .unwrap();
        assert_eq!(description_task.slot, Some(Slot::YoutubeAutomatic));
        assert_eq!(description_task.parent_id, Some(parent.id()));
        assert!(
            snapshot
                .active
                .iter()
                .any(|task| task.kind == "drive.read" && task.slot == Some(Slot::Others))
        );
        drop(drive);
        drop(ai);
        drop(description);
        drop(tasks.other("openrouter.models", None).await);
        drop(download);
    }

    #[tokio::test]
    async fn network_slots_do_not_create_tasks_per_decoder_range() {
        use crate::youtube_resolver::scheduler::{Priority, Scheduler};
        let scheduler = Scheduler::default();
        let tasks = Tasks::default();
        let preparation = scheduler
            .acquire(&tasks, "youtube.prebuffer", Priority::Prebuffer)
            .await;
        let mut decoder = Box::pin(scheduler.stream_slot(true));
        assert!(futures_util::poll!(&mut decoder).is_pending());
        drop(preparation);
        drop(decoder.await);
        drop(scheduler.stream_slot(false).await);
        drop(scheduler.stream_slot(false).await);
        assert_eq!(scheduler.playback_count(), 2);
        let state = tasks.state.lock().unwrap();
        assert!(state.active.is_empty());
        assert_eq!(state.history.len(), 1);
        assert_eq!(state.history[0].kind, "youtube.prebuffer");
    }
    #[test]

    fn history_is_bounded_and_preserves_parent_wait_and_outcome() {
        let tasks = Tasks::default();
        for _ in 0..201 {
            drop(tasks.start("test", "running"));
        }
        let parent = tasks.start("parent", "running");
        let child = tasks.start_child("child", "queued", Some(parent.id()));
        child.status("waiting", Some("cooldown"));
        tasks
            .state
            .lock()
            .unwrap()
            .active
            .get_mut(&child.id)
            .unwrap()
            .waiting = Some(Instant::now() - Duration::from_millis(20));
        child.status("running", None);
        child.result(false);
        drop(child);
        let state = tasks.state.lock().unwrap();
        assert_eq!(state.history.len(), 200);
        let last = state.history.back().unwrap();
        assert_eq!(last.parent_id, Some(parent.id()));
        assert_eq!(last.last_wait, Some("cooldown"));
        assert!(last.wait_ms >= 20);
        assert_eq!(last.state, "failed");
    }

    #[cfg(any(target_os = "windows", target_os = "linux"))]
    #[test]
    fn a_batch_reports_multiple_tracks_in_one_history_entry() {
        let tasks = Tasks::default();
        let batch = tasks.start("audio_features.extract", "running");
        batch.track_completed();
        batch.track_completed();
        assert_eq!(tasks.snapshot().active[0].tracks_completed, Some(2));
        batch.result(true);
        drop(batch);
        let state = tasks.state.lock().unwrap();
        assert_eq!(state.history.len(), 1);
        assert_eq!(state.history[0].tracks_completed, Some(2));
    }

    #[tokio::test]
    async fn active_tasks_follow_scheduler_priority_then_ticket_order() {
        use crate::youtube_resolver::scheduler::{Priority, Scheduler};
        let tasks = Tasks::default();
        let scheduler = Scheduler::default();
        let download = scheduler
            .acquire(&tasks, "download", Priority::Automatic)
            .await;
        let mut metadata = Box::pin(scheduler.acquire(&tasks, "metadata", Priority::Automatic));
        let mut radio = Box::pin(scheduler.acquire(&tasks, "radio", Priority::Upcoming));
        let mut second = Box::pin(scheduler.acquire(&tasks, "second", Priority::Automatic));
        let mut search = Box::pin(scheduler.acquire(&tasks, "search", Priority::Interactive));
        for waiting in [&mut metadata, &mut radio, &mut second, &mut search] {
            assert!(futures_util::poll!(waiting).is_pending());
        }
        let parent = tasks.start("playback", "running");
        let snapshot = tasks.snapshot();
        assert_eq!(
            snapshot
                .active
                .iter()
                .map(|task| task.kind)
                .collect::<Vec<_>>(),
            [
                "download", "playback", "search", "radio", "metadata", "second"
            ]
        );
        drop((parent, download));
    }

    #[test]
    fn overlapping_jobs_have_unique_identity_and_cleanup_on_drop() {
        let tasks = Tasks::default();
        let first = tasks.start("downloads.transfer", "queued");
        let second = tasks.start("downloads.transfer", "queued");
        first.status("running", None);
        let snapshot = tasks.snapshot();
        assert_eq!(snapshot.revision, 3);
        assert_eq!(snapshot.active[0].state, "running");
        assert_ne!(first.id, second.id);
        drop(first);
        assert_eq!(tasks.snapshot().active[0].id, second.id);
        drop(second);
        assert!(tasks.snapshot().active.is_empty());
    }
}
