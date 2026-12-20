use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use vsd::{
    Error as VsdError, PlaylistDownloader,
    progress::{ProgressCallback, ProgressState},
    tokio::{self, sync::oneshot},
    tokio_util::sync::CancellationToken,
};

use super::{
    model::{
        DownloadJobSnapshot, DownloadManagerEvent, DownloadStatus, SchedulableJob, SharedStore,
        StreamDownloadStatus, settle_job,
    },
    scheduler::{spawn_scheduled_jobs, take_next_schedulable_jobs},
};
use crate::core::{
    http::build_http_client,
    muxer::{MuxPlan, clean_temp_dir, format_download_target, run_ffmpeg_mux},
    settings::{MAX_RETRIES, MAX_THREADS, MIN_RETRIES, MIN_THREADS, resolve_ffmpeg_path},
    util::non_empty_str,
};

struct GuardedProgress {
    job_id: u64,
    stream_ix: usize,
    active: Arc<AtomicBool>,
    token: CancellationToken,
    store: SharedStore,
    started_at: Instant,
    base_elapsed: u64,
}

impl ProgressCallback for GuardedProgress {
    fn on_progress(&self, state: &ProgressState) {
        if !self.active.load(Ordering::Acquire) || self.token.is_cancelled() {
            return;
        }
        let mut guard = self.store.lock().unwrap();
        let Some(record) = guard.jobs.iter_mut().find(|r| r.snapshot.id == self.job_id) else {
            return;
        };
        let job = &mut record.snapshot;
        if matches!(job.status, DownloadStatus::Pausing | DownloadStatus::Paused) {
            return;
        }
        if let Some(stream) = job.streams.get_mut(self.stream_ix) {
            stream.downloaded_parts = state.downloaded_parts;
            stream.total_parts = state.total_parts.max(state.downloaded_parts);
            stream.downloaded_bytes = state.downloaded_bytes;
            stream.estimated_bytes = state.estimated_bytes.max(state.downloaded_bytes);
            stream.speed_bps = state.speed_bps;
            stream.eta_seconds = state.eta_seconds;
            stream.percent = state.percent.clamp(0.0, 100.0);
            stream.status = StreamDownloadStatus::Downloading;
        }
        recompute_job_totals(job, self.base_elapsed + self.started_at.elapsed().as_secs());
        guard.emit(false);
    }

    fn on_finish(&self, state: &ProgressState) {
        self.on_progress(state);
    }
}

struct ActiveFlagGuard(Arc<AtomicBool>);
impl Drop for ActiveFlagGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct ActiveJobGuard {
    id: u64,
    fallback_title: String,
    token: CancellationToken,
    store: SharedStore,
    _done_tx: oneshot::Sender<()>,
    completed: bool,
}

impl Drop for ActiveJobGuard {
    fn drop(&mut self) {
        if self.completed {
            return;
        }
        let Ok(mut guard) = self.store.lock() else {
            return;
        };
        guard.active_tokens.remove(&self.id);
        if let Some(record) = guard.jobs.iter_mut().find(|r| r.snapshot.id == self.id)
            && record.snapshot.status.is_active()
        {
            let (status, stream_status, err) = if self.token.is_cancelled() {
                (DownloadStatus::Paused, StreamDownloadStatus::Paused, None)
            } else {
                (
                    DownloadStatus::Failed,
                    StreamDownloadStatus::Failed,
                    Some(format!("Download aborted for '{}'.", self.fallback_title)),
                )
            };
            settle_job(&mut record.snapshot, status, stream_status, err, None);
        }
        guard.emit(true);
    }
}

fn recompute_job_totals(job: &mut DownloadJobSnapshot, elapsed_secs: u64) {
    let (mut done, mut total, mut bytes, mut est, mut speed, mut eta) = (0, 0, 0, 0, 0.0f64, 0);
    for s in &job.streams {
        done += s.downloaded_parts;
        total += s.total_parts.max(s.downloaded_parts);
        bytes += s.downloaded_bytes;
        est += s.estimated_bytes.max(s.downloaded_bytes);
        if s.status == StreamDownloadStatus::Downloading {
            speed = s.speed_bps;
            eta = s.eta_seconds;
        }
    }
    job.downloaded_bytes = bytes;
    job.estimated_bytes = est;
    job.speed_bps = speed;
    job.eta_seconds = eta;
    job.elapsed_secs = elapsed_secs;
    job.overall_percent = if total > 0 {
        ((done as f32 / total as f32) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
}

fn mark_stream_completed(
    store: &SharedStore,
    job_id: u64,
    stream_ix: usize,
    elapsed: u64,
    recompute: bool,
) {
    let mut guard = store.lock().unwrap();
    if let Some(record) = guard.jobs.iter_mut().find(|r| r.snapshot.id == job_id) {
        let job = &mut record.snapshot;
        if let Some(s) = job.streams.get_mut(stream_ix) {
            s.status = StreamDownloadStatus::Completed;
            s.percent = 100.0;
            if recompute {
                s.downloaded_parts = s.total_parts.max(s.downloaded_parts);
            }
            s.speed_bps = 0.0;
            s.eta_seconds = 0;
        }
        if recompute {
            recompute_job_totals(job, elapsed);
        }
    }
    guard.emit(true);
}

/// Execute a job, returning `Err(None)` on cancellation/pause or `Err(Some(msg))` on failure.
async fn execute_job(
    scheduled: &SchedulableJob,
    store: &SharedStore,
    started_at: Instant,
) -> Result<std::path::PathBuf, Option<String>> {
    let (id, token, req, temp_dir, mux_plan, base_elapsed) = (
        scheduled.id,
        &scheduled.token,
        &scheduled.request,
        &scheduled.temp_dir,
        &scheduled.mux_plan,
        scheduled.elapsed_secs,
    );
    if token.is_cancelled() {
        return Err(None);
    }

    let client = build_http_client(
        &req.headers,
        req.cookies_netscape.as_deref(),
        req.cookies_file.as_deref(),
        req.proxy.as_deref(),
    )
    .map_err(|e| (!token.is_cancelled()).then_some(e))?;

    let mut dl = PlaylistDownloader::new(&client)
        .decrypt(req.decrypt)
        .directory(temp_dir)
        .keys(req.keys.clone())
        .retries(req.retries.clamp(MIN_RETRIES, MAX_RETRIES))
        .threads(req.threads.clamp(MIN_THREADS, MAX_THREADS));
    if let Some(query) = non_empty_str(req.query.as_deref()) {
        dl = dl.query(query);
    }
    let config = dl.get_config().clone();

    {
        let mut guard = store.lock().unwrap();
        if token.is_cancelled() {
            return Err(None);
        }
        if let Some(record) = guard.jobs.iter_mut().find(|r| r.snapshot.id == id) {
            record.snapshot.status = DownloadStatus::Downloading;
        }
        guard.emit(true);
    }

    let mut downloaded = Vec::with_capacity(req.selected_streams.len());
    for (ix, stream) in req.selected_streams.iter().enumerate() {
        {
            let mut guard = store.lock().unwrap();
            if token.is_cancelled() {
                return Err(None);
            }
            if let Some(record) = guard.jobs.iter_mut().find(|r| r.snapshot.id == id)
                && let Some(s) = record.snapshot.streams.get_mut(ix)
            {
                s.status = StreamDownloadStatus::Downloading;
            }
            guard.emit(true);
        }

        let active = Arc::new(AtomicBool::new(true));
        let _active_guard = ActiveFlagGuard(active.clone());
        let cb = Arc::new(GuardedProgress {
            job_id: id,
            stream_ix: ix,
            active,
            token: token.clone(),
            store: store.clone(),
            started_at,
            base_elapsed,
        });

        match stream.download(&config, cb, token).await {
            Ok(info) => {
                downloaded.push(info);
                mark_stream_completed(
                    store,
                    id,
                    ix,
                    base_elapsed + started_at.elapsed().as_secs(),
                    true,
                );
            }
            Err(VsdError::DownloadInterrupted) => return Err(None),
            Err(VsdError::MissingSegments) if !token.is_cancelled() => {
                mark_stream_completed(
                    store,
                    id,
                    ix,
                    base_elapsed + started_at.elapsed().as_secs(),
                    false,
                );
            }
            Err(_) if token.is_cancelled() => return Err(None),
            Err(err) => return Err(Some(err.to_string())),
        }
    }

    if token.is_cancelled() {
        return Err(None);
    }

    let MuxPlan::Mux { output_path, .. } = mux_plan else {
        return Ok(temp_dir.clone());
    };
    let ffmpeg_bin = resolve_ffmpeg_path(req.ffmpeg_path.as_deref()).ok_or_else(|| {
        Some(
            "ffmpeg could not be located. Install ffmpeg or configure its path in Settings."
                .to_owned(),
        )
    })?;

    {
        let mut guard = store.lock().unwrap();
        if token.is_cancelled() {
            return Err(None);
        }
        if let Some(record) = guard.jobs.iter_mut().find(|r| r.snapshot.id == id) {
            record.snapshot.status = DownloadStatus::Muxing;
            record.snapshot.speed_bps = 0.0;
            record.snapshot.eta_seconds = 0;
        }
        guard.emit(true);
    }

    run_ffmpeg_mux(&ffmpeg_bin, &downloaded, output_path)
        .await
        .map_err(Some)?;
    clean_temp_dir(&downloaded, temp_dir).await.map_err(Some)?;
    Ok(output_path.clone())
}

pub(super) async fn run_download_job(
    scheduled: SchedulableJob,
    done_tx: oneshot::Sender<()>,
    store: SharedStore,
) {
    let started_at = Instant::now();
    let mut job_guard = ActiveJobGuard {
        id: scheduled.id,
        fallback_title: scheduled.title.clone(),
        token: scheduled.token.clone(),
        store: store.clone(),
        _done_tx: done_tx,
        completed: false,
    };

    let result = execute_job(&scheduled, &store, started_at).await;
    let elapsed = scheduled.elapsed_secs + started_at.elapsed().as_secs();
    job_guard.completed = true;

    let (batch, completed_event) = {
        let mut guard = store.lock().unwrap();
        guard.active_tokens.remove(&scheduled.id);
        let mut completed_event = None;
        if let Some(record) = guard
            .jobs
            .iter_mut()
            .find(|r| r.snapshot.id == scheduled.id)
        {
            match result {
                Ok(final_output) => {
                    let job = &mut record.snapshot;
                    job.status = DownloadStatus::Completed;
                    job.overall_percent = 100.0;
                    job.speed_bps = 0.0;
                    job.eta_seconds = 0;
                    job.elapsed_secs = elapsed;
                    job.output_path = Some(final_output);
                    job.error = None;
                    completed_event = Some((
                        guard.events_tx.clone(),
                        format_download_target(&scheduled.mux_plan, &scheduled.temp_dir),
                    ));
                }
                Err(None) => settle_job(
                    &mut record.snapshot,
                    DownloadStatus::Paused,
                    StreamDownloadStatus::Paused,
                    None,
                    Some(elapsed),
                ),
                Err(Some(msg)) => settle_job(
                    &mut record.snapshot,
                    DownloadStatus::Failed,
                    StreamDownloadStatus::Failed,
                    Some(msg),
                    Some(elapsed),
                ),
            }
        }
        let batch = take_next_schedulable_jobs(&mut guard);
        guard.emit(true);
        (batch, completed_event)
    };

    spawn_scheduled_jobs(&tokio::runtime::Handle::current(), &store, batch);
    if let Some((tx, target)) = completed_event {
        let _ = tx.send(DownloadManagerEvent::JobCompleted { target });
    }
}
