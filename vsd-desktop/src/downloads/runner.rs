use std::{
    path::PathBuf,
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
    DownloadJobSnapshot, DownloadManagerEvent, DownloadStatus, SchedulableJob, SharedStore,
    StreamDownloadStatus, settle_job, spawn_jobs, take_next_jobs,
};
use crate::core::{
    http::build_http_client,
    muxer::{MuxPlan, clean_temp_dir, format_download_target, run_ffmpeg_mux},
    non_empty_str,
    settings::{MAX_RETRIES, MAX_THREADS, MIN_RETRIES, MIN_THREADS, resolve_ffmpeg_path},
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
        let mut g = self.store.lock().unwrap();
        let Some(job) = g.job_mut(self.job_id) else {
            return;
        };
        if matches!(job.status, DownloadStatus::Pausing | DownloadStatus::Paused) {
            return;
        }
        if let Some(s) = job.streams.get_mut(self.stream_ix) {
            s.downloaded_parts = state.downloaded_parts;
            s.total_parts = state.total_parts.max(state.downloaded_parts);
            s.downloaded_bytes = state.downloaded_bytes;
            s.estimated_bytes = state.estimated_bytes.max(state.downloaded_bytes);
            s.speed_bps = state.speed_bps;
            s.eta_seconds = state.eta_seconds;
            s.percent = state.percent.clamp(0.0, 100.0);
            s.status = StreamDownloadStatus::Downloading;
        }
        recompute_totals(job, self.base_elapsed + self.started_at.elapsed().as_secs());
        g.emit(false);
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
    title: String,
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
        let Ok(mut g) = self.store.lock() else {
            return;
        };
        g.active_tokens.remove(&self.id);
        if let Some(job) = g.job_mut(self.id)
            && job.status.is_active()
        {
            let (st, sst, err) = if self.token.is_cancelled() {
                (DownloadStatus::Paused, StreamDownloadStatus::Paused, None)
            } else {
                (
                    DownloadStatus::Failed,
                    StreamDownloadStatus::Failed,
                    Some(format!("Download aborted for '{}'.", self.title)),
                )
            };
            settle_job(job, st, sst, err, None);
        }
        g.emit(true);
    }
}

fn recompute_totals(job: &mut DownloadJobSnapshot, elapsed: u64) {
    let (mut done, mut total, mut bytes, mut est, mut speed, mut eta) = (0, 0, 0, 0, 0.0, 0);
    for s in &job.streams {
        done += s.downloaded_parts;
        total += s.total_parts.max(s.downloaded_parts);
        bytes += s.downloaded_bytes;
        est += s.estimated_bytes.max(s.downloaded_bytes);
        if s.status == StreamDownloadStatus::Downloading {
            (speed, eta) = (s.speed_bps, s.eta_seconds);
        }
    }
    job.downloaded_bytes = bytes;
    job.estimated_bytes = est;
    job.speed_bps = speed;
    job.eta_seconds = eta;
    job.elapsed_secs = elapsed;
    job.overall_percent = if total > 0 {
        ((done as f32 / total as f32) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
}

fn update_if_active(
    store: &SharedStore,
    id: u64,
    token: &CancellationToken,
    f: impl FnOnce(&mut DownloadJobSnapshot),
) -> Result<(), Option<String>> {
    let mut g = store.lock().unwrap();
    if token.is_cancelled() {
        return Err(None);
    }
    if let Some(job) = g.job_mut(id) {
        f(job);
    }
    g.emit(true);
    Ok(())
}

fn mark_stream_done(store: &SharedStore, id: u64, ix: usize, elapsed: u64, recompute: bool) {
    let mut g = store.lock().unwrap();
    if let Some(job) = g.job_mut(id) {
        if let Some(s) = job.streams.get_mut(ix) {
            s.status = StreamDownloadStatus::Completed;
            s.percent = 100.0;
            s.speed_bps = 0.0;
            s.eta_seconds = 0;
            if recompute {
                s.downloaded_parts = s.total_parts.max(s.downloaded_parts);
            }
        }
        if recompute {
            recompute_totals(job, elapsed);
        }
    }
    g.emit(true);
}

async fn execute_job(
    job: &SchedulableJob,
    store: &SharedStore,
    started_at: Instant,
) -> Result<PathBuf, Option<String>> {
    let (id, token, req, temp_dir, mux_plan, base) = (
        job.id,
        &job.token,
        &job.request,
        &job.temp_dir,
        &job.mux_plan,
        job.elapsed_secs,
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
    if let Some(q) = non_empty_str(req.query.as_deref()) {
        dl = dl.query(q);
    }
    let config = dl.get_config().clone();
    update_if_active(store, id, token, |j| j.status = DownloadStatus::Downloading)?;

    let mut downloaded = Vec::with_capacity(req.selected_streams.len());
    for (ix, stream) in req.selected_streams.iter().enumerate() {
        update_if_active(store, id, token, |j| {
            if let Some(s) = j.streams.get_mut(ix) {
                s.status = StreamDownloadStatus::Downloading;
            }
        })?;
        let active = Arc::new(AtomicBool::new(true));
        let _guard = ActiveFlagGuard(active.clone());
        let cb = Arc::new(GuardedProgress {
            job_id: id,
            stream_ix: ix,
            active,
            token: token.clone(),
            store: store.clone(),
            started_at,
            base_elapsed: base,
        });
        match stream.download(&config, cb, token).await {
            Ok(info) => {
                downloaded.push(info);
                mark_stream_done(store, id, ix, base + started_at.elapsed().as_secs(), true);
            }
            Err(VsdError::DownloadInterrupted) => return Err(None),
            Err(VsdError::MissingSegments) if !token.is_cancelled() => {
                mark_stream_done(store, id, ix, base + started_at.elapsed().as_secs(), false)
            }
            Err(_) if token.is_cancelled() => return Err(None),
            Err(e) => return Err(Some(e.to_string())),
        }
    }
    if token.is_cancelled() {
        return Err(None);
    }
    let MuxPlan::Mux { output_path, .. } = mux_plan else {
        return Ok(temp_dir.clone());
    };
    let ffmpeg = resolve_ffmpeg_path(req.ffmpeg_path.as_deref()).ok_or_else(|| {
        Some(
            "ffmpeg could not be located. Install ffmpeg or configure its path in Settings."
                .to_owned(),
        )
    })?;
    update_if_active(store, id, token, |j| {
        j.status = DownloadStatus::Muxing;
        j.speed_bps = 0.0;
        j.eta_seconds = 0;
    })?;
    run_ffmpeg_mux(&ffmpeg, &downloaded, output_path)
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
    let mut guard = ActiveJobGuard {
        id: scheduled.id,
        title: scheduled.title.clone(),
        token: scheduled.token.clone(),
        store: store.clone(),
        _done_tx: done_tx,
        completed: false,
    };
    let result = execute_job(&scheduled, &store, started_at).await;
    let elapsed = scheduled.elapsed_secs + started_at.elapsed().as_secs();
    guard.completed = true;

    let (batch, completed) = {
        let mut g = store.lock().unwrap();
        g.active_tokens.remove(&scheduled.id);
        let ok = result.is_ok();
        let mut completed = None;
        if let Some(job) = g.job_mut(scheduled.id) {
            match result {
                Ok(out) => {
                    job.status = DownloadStatus::Completed;
                    job.overall_percent = 100.0;
                    job.speed_bps = 0.0;
                    job.eta_seconds = 0;
                    job.elapsed_secs = elapsed;
                    job.output_path = Some(out);
                    job.error = None;
                }
                Err(None) => settle_job(
                    job,
                    DownloadStatus::Paused,
                    StreamDownloadStatus::Paused,
                    None,
                    Some(elapsed),
                ),
                Err(Some(msg)) => settle_job(
                    job,
                    DownloadStatus::Failed,
                    StreamDownloadStatus::Failed,
                    Some(msg),
                    Some(elapsed),
                ),
            }
            if ok {
                completed = Some((
                    g.events_tx.clone(),
                    format_download_target(&scheduled.mux_plan, &scheduled.temp_dir),
                ));
            }
        }
        let batch = take_next_jobs(&mut g);
        g.emit(true);
        (batch, completed)
    };
    spawn_jobs(&tokio::runtime::Handle::current(), &store, batch);
    if let Some((tx, target)) = completed {
        let _ = tx.send(DownloadManagerEvent::JobCompleted { target });
    }
}
