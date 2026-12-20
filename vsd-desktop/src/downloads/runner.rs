use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use vsd::{
    Error as VsdError, PlaylistDownloader, Stream,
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
use crate::{
    muxer::{MuxPlan, clean_temp_dir, format_download_target, run_ffmpeg_mux},
    settings::{
        MAX_RETRIES, MAX_THREADS, MIN_RETRIES, MIN_THREADS, build_http_client, resolve_ffmpeg_path,
    },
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
        let cancelled = self.token.is_cancelled();
        if let Some(record) = guard.jobs.iter_mut().find(|r| r.snapshot.id == self.id)
            && record.snapshot.status.is_active()
        {
            let (status, stream_status, err) = if cancelled {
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
    let mut parts_done = 0usize;
    let mut parts_total = 0usize;
    let mut downloaded_bytes = 0usize;
    let mut estimated_bytes = 0usize;
    let mut active_speed = 0.0f64;
    let mut active_eta = 0usize;

    for s in &job.streams {
        parts_done += s.downloaded_parts;
        parts_total += s.total_parts.max(s.downloaded_parts);
        downloaded_bytes += s.downloaded_bytes;
        estimated_bytes += s.estimated_bytes.max(s.downloaded_bytes);
        if s.status == StreamDownloadStatus::Downloading {
            active_speed = s.speed_bps;
            active_eta = s.eta_seconds;
        }
    }

    job.downloaded_bytes = downloaded_bytes;
    job.estimated_bytes = estimated_bytes;
    job.speed_bps = active_speed;
    job.eta_seconds = active_eta;
    job.elapsed_secs = elapsed_secs;
    job.overall_percent = if parts_total > 0 {
        ((parts_done as f32 / parts_total as f32) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
}

fn mark_stream_completed(
    store: &SharedStore,
    job_id: u64,
    stream_ix: usize,
    elapsed_secs: u64,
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
            recompute_job_totals(job, elapsed_secs);
        }
    }
    guard.emit(true);
}

pub(super) async fn run_download_job(scheduled: SchedulableJob, store: SharedStore) {
    let id = scheduled.id;
    let token = scheduled.token;
    let req = scheduled.request;
    let temp_dir = scheduled.temp_dir;
    let mux_plan = scheduled.mux_plan;
    let base_elapsed = scheduled.elapsed_secs;
    let job_started = Instant::now();

    let mut job_guard = ActiveJobGuard {
        id,
        fallback_title: scheduled.title,
        token: token.clone(),
        store: store.clone(),
        _done_tx: scheduled.done_tx,
        completed: false,
    };

    let mut finish_with_error = |err_msg: String, cancelled: bool| {
        job_guard.completed = true;
        let batch = {
            let mut guard = store.lock().unwrap();
            guard.active_tokens.remove(&id);
            if let Some(record) = guard.jobs.iter_mut().find(|r| r.snapshot.id == id) {
                let (status, stream_status, err) = if cancelled {
                    (DownloadStatus::Paused, StreamDownloadStatus::Paused, None)
                } else {
                    (
                        DownloadStatus::Failed,
                        StreamDownloadStatus::Failed,
                        Some(err_msg),
                    )
                };
                settle_job(
                    &mut record.snapshot,
                    status,
                    stream_status,
                    err,
                    Some(base_elapsed + job_started.elapsed().as_secs()),
                );
            }
            let batch = take_next_schedulable_jobs(&mut guard);
            guard.emit(true);
            batch
        };
        spawn_scheduled_jobs(&tokio::runtime::Handle::current(), &store, batch);
    };

    if token.is_cancelled() {
        finish_with_error("Download paused.".to_owned(), true);
        return;
    }

    let client = match build_http_client(
        &req.headers,
        req.cookies_netscape.as_deref(),
        req.cookies_file.as_deref(),
        req.proxy.as_deref(),
    ) {
        Ok(c) => c,
        Err(e) => {
            finish_with_error(e, token.is_cancelled());
            return;
        }
    };

    let mut dl = PlaylistDownloader::new(&client)
        .decrypt(req.decrypt)
        .directory(&temp_dir)
        .keys(req.keys)
        .retries(req.retries.clamp(MIN_RETRIES, MAX_RETRIES))
        .threads(req.threads.clamp(MIN_THREADS, MAX_THREADS));

    if let Some(query) = non_empty_str(req.query.as_deref()) {
        dl = dl.query(query);
    }
    let config = dl.get_config().clone();

    {
        let mut guard = store.lock().unwrap();
        if token.is_cancelled() {
            drop(guard);
            finish_with_error("Download paused.".to_owned(), true);
            return;
        }
        if let Some(record) = guard.jobs.iter_mut().find(|r| r.snapshot.id == id) {
            record.snapshot.status = DownloadStatus::Downloading;
        }
        guard.emit(true);
    }

    let mut downloaded_streams: Vec<Stream> = Vec::with_capacity(req.selected_streams.len());

    for (ix, stream) in req.selected_streams.iter().enumerate() {
        {
            let mut guard = store.lock().unwrap();
            if token.is_cancelled() {
                drop(guard);
                finish_with_error("Download paused.".to_owned(), true);
                return;
            }
            if let Some(record) = guard.jobs.iter_mut().find(|r| r.snapshot.id == id)
                && let Some(s) = record.snapshot.streams.get_mut(ix)
            {
                s.status = StreamDownloadStatus::Downloading;
            }
            guard.emit(true);
        }

        let active_flag = Arc::new(AtomicBool::new(true));
        let _active_guard = ActiveFlagGuard(active_flag.clone());
        let progress_cb = Arc::new(GuardedProgress {
            job_id: id,
            stream_ix: ix,
            active: active_flag,
            token: token.clone(),
            store: store.clone(),
            started_at: job_started,
            base_elapsed,
        });

        match stream.download(&config, progress_cb, &token).await {
            Ok(info) => {
                downloaded_streams.push(info);
                mark_stream_completed(
                    &store,
                    id,
                    ix,
                    base_elapsed + job_started.elapsed().as_secs(),
                    true,
                );
            }
            Err(VsdError::DownloadInterrupted) => {
                finish_with_error("Download paused.".to_owned(), true);
                return;
            }
            Err(VsdError::MissingSegments) => {
                if token.is_cancelled() {
                    finish_with_error("Download paused.".to_owned(), true);
                    return;
                }
                mark_stream_completed(
                    &store,
                    id,
                    ix,
                    base_elapsed + job_started.elapsed().as_secs(),
                    false,
                );
            }
            Err(err) => {
                if token.is_cancelled() {
                    finish_with_error("Download paused.".to_owned(), true);
                } else {
                    finish_with_error(err.to_string(), false);
                }
                return;
            }
        }
    }

    if token.is_cancelled() {
        finish_with_error("Download paused.".to_owned(), true);
        return;
    }

    let final_output = match &mux_plan {
        MuxPlan::Mux { output_path, .. } => {
            let Some(ffmpeg_bin) = resolve_ffmpeg_path(req.ffmpeg_path.as_deref()) else {
                finish_with_error(
                    "ffmpeg could not be located. Install ffmpeg or configure its path in Settings."
                        .to_owned(),
                    false,
                );
                return;
            };

            {
                let mut guard = store.lock().unwrap();
                if token.is_cancelled() {
                    drop(guard);
                    finish_with_error("Download paused.".to_owned(), true);
                    return;
                }
                if let Some(record) = guard.jobs.iter_mut().find(|r| r.snapshot.id == id) {
                    record.snapshot.status = DownloadStatus::Muxing;
                    record.snapshot.speed_bps = 0.0;
                    record.snapshot.eta_seconds = 0;
                }
                guard.emit(true);
            }

            if let Err(err) = run_ffmpeg_mux(&ffmpeg_bin, &downloaded_streams, output_path).await {
                finish_with_error(err, false);
                return;
            }

            if let Err(err) = clean_temp_dir(&downloaded_streams, &temp_dir).await {
                finish_with_error(err, false);
                return;
            }

            output_path.clone()
        }
        MuxPlan::NoMux => temp_dir.clone(),
    };

    let target = format_download_target(&mux_plan, &temp_dir);
    job_guard.completed = true;
    let (batch, events_tx) = {
        let mut guard = store.lock().unwrap();
        guard.active_tokens.remove(&id);
        if let Some(record) = guard.jobs.iter_mut().find(|r| r.snapshot.id == id) {
            let job = &mut record.snapshot;
            job.status = DownloadStatus::Completed;
            job.overall_percent = 100.0;
            job.speed_bps = 0.0;
            job.eta_seconds = 0;
            job.elapsed_secs = base_elapsed + job_started.elapsed().as_secs();
            job.output_path = Some(final_output);
            job.error = None;
        }
        let batch = take_next_schedulable_jobs(&mut guard);
        guard.emit(true);
        (batch, guard.events_tx.clone())
    };
    spawn_scheduled_jobs(&tokio::runtime::Handle::current(), &store, batch);
    let _ = events_tx.send(DownloadManagerEvent::JobCompleted { target });
}
