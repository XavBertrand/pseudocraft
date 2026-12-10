//! Optional advice jobs. No result can edit the review or approve a decision.
use super::{AppHandle, Error, Selection};
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Copy, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    Augmentation,
    Validator,
}

#[cfg(feature = "local-llm")]
pub(super) use native::Assistance;
#[cfg(feature = "local-llm")]
use native::{cancel, poll, start};

#[cfg(feature = "local-llm")]
mod native {
    use super::{Kind, Value};
    use crate::experimental::{
        AppHandle, Error, Manager, Selection, State, async_runtime,
        workspace::{AssistanceRequest, AssistanceStamp},
    };
    use anonym_core::txt::{
        augmentation::augment_text_progressive,
        contextual::{LocalContextualValidator, advise_review_progressive},
    };
    use serde_json::json;
    use std::{
        path::Path,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicU32, Ordering},
        },
        thread,
        time::Duration,
    };

    #[derive(Default)]
    pub(crate) struct Assistance {
        jobs: Mutex<[Option<Arc<Job>>; 2]>,
        next_id: AtomicU32,
        active: Arc<AtomicU32>,
    }

    struct Permit(Arc<AtomicU32>);
    impl Drop for Permit {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::AcqRel);
        }
    }

    struct Job {
        id: u32,
        selection: Selection,
        token: String,
        kind: Kind,
        stamp: AssistanceStamp,
        model_generation: u64,
        budget: usize,
        cancelled: AtomicBool,
        waiting_for_model: AtomicBool,
        progress: Mutex<Option<Value>>,
        status: Mutex<Status>,
    }

    #[derive(Clone)]
    enum Status {
        Running,
        Finished(Value),
        Cancelled,
        Failed(Error),
    }

    impl Kind {
        fn slot(self) -> usize {
            match self {
                Self::Augmentation => 0,
                Self::Validator => 1,
            }
        }
        fn augmentation(self) -> bool {
            self == Self::Augmentation
        }
    }

    impl Job {
        fn same_review(&self, selection: &Selection, token: &str, stamp: &AssistanceStamp) -> bool {
            &self.selection == selection && self.token == token && &self.stamp == stamp
        }

        fn valid_review(&self, state: &State) -> bool {
            state
                .workspace()
                .and_then(|w| w.assistance_stamp(&self.selection, &self.token))
                .is_ok_and(|stamp| stamp == self.stamp)
        }

        fn model_current(&self, state: &State) -> bool {
            state
                .assistance_model(self.kind.augmentation())
                .is_some_and(|(generation, _)| generation == self.model_generation)
        }

        fn cancel(&self) {
            self.cancelled.store(true, Ordering::Release);
            if let Ok(mut status) = self.status.lock() {
                *status = Status::Cancelled;
            }
        }

        fn finish(&self, status: Status) {
            if let Ok(mut current) = self.status.lock() {
                if !self.cancelled.load(Ordering::Acquire) {
                    *current = status;
                }
            }
        }

        fn assess(&self, state: &State, request: AssistanceRequest, path: &Path) -> Status {
            let cancelled = || {
                self.cancelled.load(Ordering::Acquire)
                    || !self.valid_review(state)
                    || !self.model_current(state)
            };
            // At most two workers may exist, and the llama model is serial.
            // A waiting job can be cancelled without waiting for the model.
            let mut slot = loop {
                if cancelled() {
                    return Status::Cancelled;
                }
                match state.contextual_validator.try_lock() {
                    Ok(slot) => break slot,
                    Err(std::sync::TryLockError::WouldBlock) => {
                        thread::sleep(Duration::from_millis(20));
                    }
                    Err(std::sync::TryLockError::Poisoned(_)) => {
                        return Status::Failed(Error::OperationUnavailable);
                    }
                }
            };
            if cancelled() {
                return Status::Cancelled;
            }
            if slot.is_none() {
                match LocalContextualValidator::load(path) {
                    Ok(model) => *slot = Some(model),
                    Err(_) => return Status::Failed(Error::OperationUnavailable),
                }
            }
            self.waiting_for_model.store(false, Ordering::Release);
            let model = slot.as_ref().expect("checked local model");
            if cancelled() {
                return Status::Cancelled;
            }
            let save_progress = |value: Value| {
                if !cancelled()
                    && let Ok(mut progress) = self.progress.lock()
                {
                    *progress = Some(value);
                }
            };
            let result = match self.kind {
                Kind::Augmentation => {
                    let result = augment_text_progressive(
                        model,
                        &request.source,
                        self.budget,
                        &cancelled,
                        &mut |value| save_progress(json!(value)),
                    );
                    request
                        .report
                        .advise_local_augmentation(request.source.as_bytes(), &result)
                        .map(|report| json!({"progress":report.progress,"augmentation":report}))
                        .map_err(Error::from)
                }
                Kind::Validator => {
                    let advice = advise_review_progressive(
                        model,
                        &request.source,
                        &request.plan,
                        self.budget,
                        &cancelled,
                        &mut |value| save_progress(json!(value)),
                    );
                    Ok(json!({"progress":advice.progress,"suggestions": advice.suggestions}))
                }
            };
            if cancelled() {
                return Status::Cancelled;
            }
            match result {
                Ok(value) => Status::Finished(value),
                Err(error) => Status::Failed(error),
            }
        }
    }

    pub(super) fn start(
        app: AppHandle,
        state: &State,
        selection: Selection,
        token: String,
        kind: Kind,
        budget: Option<u32>,
    ) -> Result<u32, Error> {
        let budget = match budget {
            None => usize::MAX,
            Some(value @ 1..=4096) => value as usize,
            Some(_) => return Err(Error::InvalidSelection),
        };
        let stamp = state.workspace()?.assistance_stamp(&selection, &token)?;
        let (model_generation, path) = state
            .assistance_model(kind.augmentation())
            .ok_or(Error::OperationUnavailable)?;
        let mut jobs = state
            .assistance
            .jobs
            .lock()
            .map_err(|_| Error::ProcessingFailed)?;
        for job in jobs.iter_mut() {
            if job.as_ref().is_some_and(|job| {
                !job.same_review(&selection, &token, &stamp) || !job.model_current(state)
            }) && let Some(job) = job.take()
            {
                job.cancel();
            }
        }
        let current = &mut jobs[kind.slot()];
        if let Some(job) = current.as_ref()
            && matches!(job.status.lock().as_deref(), Ok(Status::Running))
        {
            return if job.budget == budget {
                Ok(job.id)
            } else {
                Err(Error::Busy)
            };
        }
        let request = state.workspace()?.assistance_request(&selection, &token)?;
        if request.stamp != stamp {
            return Err(Error::ReviewExpired);
        }
        let active = &state.assistance.active;
        active
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < 2).then_some(n + 1)
            })
            .map_err(|_| Error::Busy)?;
        let permit = Permit(Arc::clone(active));
        let id = state
            .assistance
            .next_id
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |id| id.checked_add(1))
            .map_err(|_| Error::OperationUnavailable)?
            + 1;
        let job = Arc::new(Job {
            id,
            selection,
            token,
            kind,
            stamp,
            model_generation,
            budget,
            cancelled: AtomicBool::new(false),
            waiting_for_model: AtomicBool::new(true),
            progress: Mutex::new(None),
            status: Mutex::new(Status::Running),
        });
        *current = Some(Arc::clone(&job));
        let _task = async_runtime::spawn_blocking(move || {
            let _permit = permit;
            let state = app.state::<State>();
            let result = job.assess(&state, request, &path);
            job.finish(result);
        });
        Ok(id)
    }

    fn current(
        state: &State,
        selection: &Selection,
        token: &str,
        kind: Kind,
        job_id: u32,
    ) -> Result<Arc<Job>, Error> {
        let stamp = state.workspace()?.assistance_stamp(selection, token)?;
        let job = state
            .assistance
            .jobs
            .lock()
            .map_err(|_| Error::ProcessingFailed)?[kind.slot()]
        .as_ref()
        .filter(|job| job.id == job_id && job.same_review(selection, token, &stamp))
        .cloned()
        .ok_or(Error::ReviewExpired)?;
        if !job.model_current(state) {
            job.cancel();
            return Err(Error::OperationUnavailable);
        }
        Ok(job)
    }

    pub(super) fn poll(
        state: &State,
        selection: &Selection,
        token: &str,
        kind: Kind,
        job_id: u32,
    ) -> Result<Value, Error> {
        let job = current(state, selection, token, kind, job_id)?;
        let status = job
            .status
            .lock()
            .map_err(|_| Error::ProcessingFailed)?
            .clone();
        let progress = job
            .progress
            .lock()
            .map_err(|_| Error::ProcessingFailed)?
            .clone();
        let mut value = match status {
            Status::Running => {
                json!({"status":"running","waitingForModel":job.waiting_for_model.load(Ordering::Acquire)})
            }
            Status::Cancelled => json!({"status":"cancelled"}),
            Status::Failed(error) => json!({"status":"failed","error":error}),
            Status::Finished(mut result) => {
                result["status"] = json!("complete");
                result
            }
        };
        if value.get("progress").is_none()
            && let Some(progress) = &progress
        {
            value["progress"] = progress.clone();
        }
        // Reconfirm both identity and exact active job after copying the response.
        current(state, selection, token, kind, job_id)?;
        if job.cancelled.load(Ordering::Acquire) || value["status"] == "cancelled" {
            let mut value = json!({"status":"cancelled"});
            if let Some(mut progress) = progress {
                progress["cancelled"] = json!(true);
                value["progress"] = progress;
            }
            return Ok(value);
        }
        Ok(value)
    }

    pub(super) fn cancel(
        state: &State,
        selection: &Selection,
        token: &str,
        kind: Kind,
        job_id: u32,
    ) -> Result<(), Error> {
        current(state, selection, token, kind, job_id)?.cancel();
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn selection(generation: u32) -> Selection {
            serde_json::from_value(json!({"caseId":"fictif","generation":generation})).unwrap()
        }

        fn job() -> Job {
            Job {
                id: 1,
                selection: selection(1),
                token: "jeton-fictif".into(),
                kind: Kind::Augmentation,
                stamp: AssistanceStamp::synthetic(0),
                model_generation: 1,
                budget: usize::MAX,
                cancelled: AtomicBool::new(false),
                waiting_for_model: AtomicBool::new(true),
                progress: Mutex::new(None),
                status: Mutex::new(Status::Running),
            }
        }

        #[test]
        fn cancelled_job_cannot_be_completed_later() {
            let job = job();
            job.cancel();
            job.finish(Status::Finished(json!({"suggestions":[1]})));
            assert!(matches!(*job.status.lock().unwrap(), Status::Cancelled));
        }

        #[test]
        fn identity_requires_selection_generation_token_and_review_epoch() {
            let job = job();
            let start = AssistanceStamp::synthetic(0);
            let resumed = AssistanceStamp::synthetic(1);
            assert!(job.same_review(&selection(1), "jeton-fictif", &start));
            assert!(!job.same_review(&selection(2), "jeton-fictif", &start));
            assert!(!job.same_review(&selection(1), "autre", &start));
            assert!(!job.same_review(&selection(1), "jeton-fictif", &resumed));
        }
    }
}

#[tauri::command]
pub(super) async fn start_txt_assistance(
    app: AppHandle,
    selection: Selection,
    token: String,
    kind: Kind,
    budget: Option<u32>,
) -> Result<u32, Error> {
    #[cfg(feature = "local-llm")]
    {
        let handle = app.clone();
        super::worker(app, move |state| {
            start(handle, state, selection, token, kind, budget)
        })
        .await
    }
    #[cfg(not(feature = "local-llm"))]
    {
        let _ = (app, selection, token, kind, budget);
        Err(Error::OperationUnavailable)
    }
}

#[tauri::command]
pub(super) async fn poll_txt_assistance(
    app: AppHandle,
    selection: Selection,
    token: String,
    kind: Kind,
    job_id: u32,
) -> Result<Value, Error> {
    #[cfg(feature = "local-llm")]
    {
        super::worker(app, move |state| {
            poll(state, &selection, &token, kind, job_id)
        })
        .await
    }
    #[cfg(not(feature = "local-llm"))]
    {
        let _ = (app, selection, token, kind, job_id);
        Err(Error::OperationUnavailable)
    }
}

#[tauri::command]
pub(super) async fn cancel_txt_assistance(
    app: AppHandle,
    selection: Selection,
    token: String,
    kind: Kind,
    job_id: u32,
) -> Result<(), Error> {
    #[cfg(feature = "local-llm")]
    {
        super::worker(app, move |state| {
            cancel(state, &selection, &token, kind, job_id)
        })
        .await
    }
    #[cfg(not(feature = "local-llm"))]
    {
        let _ = (app, selection, token, kind, job_id);
        Err(Error::OperationUnavailable)
    }
}
