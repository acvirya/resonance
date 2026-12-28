use serde::Serialize;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::Emitter;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Task {
    id: u64,
    kind: &'static str,
    state: &'static str,
    reason: Option<&'static str>,
    percent: Option<f64>,
    started_at: i64,
}

#[derive(Default)]
struct State {
    revision: u64,
    next_id: u64,
    active: BTreeMap<u64, Task>,
}

#[derive(Serialize)]
pub struct Snapshot {
    revision: u64,
    active: Vec<Task>,
}

#[derive(Clone, Default)]
pub(crate) struct Tasks {
    state: Arc<Mutex<State>>,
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

impl Tasks {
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
        Snapshot {
            revision: state.revision,
            active: state.active.values().cloned().collect(),
        }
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
        let id = self.change(|state| {
            state.next_id += 1;
            let id = state.next_id;
            state.active.insert(
                id,
                Task {
                    id,
                    kind,
                    state: initial,
                    reason: None,
                    percent: None,
                    started_at: crate::persistence::now(),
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
    pub fn status(&self, status: &'static str, reason: Option<&'static str>) {
        self.tasks.change(|state| {
            let task = state.active.get_mut(&self.id).unwrap();
            task.state = status;
            task.reason = reason;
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
            state.active.remove(&self.id);
        });
    }
}

#[tauri::command]
pub(crate) fn task_snapshot(tasks: tauri::State<'_, Tasks>) -> Snapshot {
    tasks.snapshot()
}

#[cfg(test)]
mod tests {
    use super::*;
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
