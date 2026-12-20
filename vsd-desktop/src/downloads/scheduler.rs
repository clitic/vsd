use std::{
    fs,
    path::{Path, PathBuf},
};

use vsd::{
    playlist::MediaPlaylist,
    tokio::{self, sync::oneshot},
    tokio_util::sync::CancellationToken,
};

use super::{
    model::{
        DownloadStatus, JobControl, SchedulableJob, SharedStore, StoreInner, StreamDownloadStatus,
        settle_active_streams,
    },
    runner::run_download_job,
};
use crate::core::muxer::{MuxPlan, check_output_conflict, unmuxed_streams_downloaded};

pub(super) fn check_conflict_with_hash(
    store: &SharedStore,
    selected: &[&MediaPlaylist],
    job_hash: &str,
    mux_plan: &MuxPlan,
    download_dir: &Path,
) -> Option<String> {
    let temp_dir = download_dir.join(job_hash);
    let (active_output_paths, active_temp, has_completed_nomux) = {
        let guard = store.lock().unwrap();
        let active_output_paths: Vec<PathBuf> = if mux_plan.will_mux() {
            guard
                .jobs
                .iter()
                .filter(|r| r.snapshot.status.is_active())
                .filter_map(|r| r.snapshot.mux_plan.output_path().cloned())
                .collect()
        } else {
            Vec::new()
        };
        let active_temp = if mux_plan.will_mux() {
            guard.jobs.iter().any(|r| {
                r.snapshot.status.is_active()
                    && matches!(r.snapshot.mux_plan, MuxPlan::NoMux)
                    && r.snapshot.temp_dir == temp_dir
            })
        } else {
            guard
                .jobs
                .iter()
                .any(|r| r.snapshot.status.is_active() && r.snapshot.temp_dir == temp_dir)
        };
        let has_completed_nomux = guard.jobs.iter().any(|r| {
            r.snapshot.status == DownloadStatus::Completed
                && matches!(r.snapshot.mux_plan, MuxPlan::NoMux)
                && r.snapshot.temp_dir == temp_dir
        });
        (active_output_paths, active_temp, has_completed_nomux)
    };

    if let MuxPlan::Mux { output_path, .. } = mux_plan
        && let Some(message) = check_output_conflict(output_path, &active_output_paths)
    {
        return Some(message);
    }

    if active_temp {
        return Some(format!(
            "Folder '{}' is already being downloaded.",
            temp_dir.display()
        ));
    }
    if (has_completed_nomux && temp_dir.is_dir()) || unmuxed_streams_downloaded(selected, &temp_dir)
    {
        return Some(format!(
            "Folder '{}' is already downloaded.",
            temp_dir.display()
        ));
    }
    None
}

pub(super) fn pause_job_locked(guard: &mut StoreInner, id: u64) -> bool {
    let Some(job_ix) = guard.jobs.iter().position(|r| r.snapshot.id == id) else {
        return false;
    };
    let status = guard.jobs[job_ix].snapshot.status;
    if !matches!(
        status,
        DownloadStatus::Queued | DownloadStatus::Downloading | DownloadStatus::Pausing
    ) {
        return false;
    }

    if let Some(ctrl) = guard.active_tokens.get(&id) {
        ctrl.token.cancel();
        if status != DownloadStatus::Pausing {
            let job = &mut guard.jobs[job_ix].snapshot;
            job.status = DownloadStatus::Pausing;
            job.speed_bps = 0.0;
            job.eta_seconds = 0;
            return true;
        }
        return false;
    }

    let job = &mut guard.jobs[job_ix].snapshot;
    job.status = DownloadStatus::Paused;
    job.speed_bps = 0.0;
    job.eta_seconds = 0;
    settle_active_streams(job, StreamDownloadStatus::Paused);
    true
}

pub(super) fn resume_job_locked(guard: &mut StoreInner, id: u64) -> Result<(), String> {
    let Some(record) = guard.jobs.iter().find(|r| r.snapshot.id == id) else {
        return Err("Download job not found.".to_owned());
    };
    let job = &record.snapshot;
    if !job.status.is_resumable() {
        return Err("Download is not in a resumable state.".to_owned());
    }
    if let Some(output_path) = job.mux_plan.output_path() {
        let active: Vec<PathBuf> = guard
            .jobs
            .iter()
            .filter(|r| r.snapshot.id != id && r.snapshot.status.is_active())
            .filter_map(|r| r.snapshot.mux_plan.output_path().cloned())
            .collect();
        if let Some(conflict) = check_output_conflict(output_path, &active) {
            return Err(conflict);
        }
    } else if guard.jobs.iter().any(|r| {
        r.snapshot.id != id && r.snapshot.status.is_active() && r.snapshot.temp_dir == job.temp_dir
    }) {
        return Err(format!(
            "Folder '{}' is already being downloaded.",
            job.temp_dir.display()
        ));
    }

    if let Some(record) = guard.jobs.iter_mut().find(|r| r.snapshot.id == id) {
        let job = &mut record.snapshot;
        job.status = DownloadStatus::Queued;
        job.error = None;
        for s in &mut job.streams {
            if matches!(
                s.status,
                StreamDownloadStatus::Paused | StreamDownloadStatus::Failed
            ) {
                s.status = StreamDownloadStatus::Pending;
            }
        }
    }
    Ok(())
}

pub(super) fn delete_job_disk_artifacts(
    temp_dir: Option<PathBuf>,
    mux_output: Option<PathBuf>,
    final_output: Option<PathBuf>,
) {
    if let Some(dir) = temp_dir
        && dir.exists()
    {
        let _ = fs::remove_dir_all(dir);
    }
    for file in [mux_output, final_output].into_iter().flatten() {
        if file.is_file() {
            let _ = fs::remove_file(file);
        }
    }
}

pub(super) fn take_next_schedulable_jobs(
    guard: &mut StoreInner,
) -> Vec<(SchedulableJob, oneshot::Sender<()>)> {
    let limit = guard.max_concurrent.max(1);
    let mut to_spawn = Vec::new();

    while guard.active_tokens.len() < limit {
        let Some(record) = guard.jobs.iter().rev().find(|r| {
            r.snapshot.status == DownloadStatus::Queued
                && !guard.active_tokens.contains_key(&r.snapshot.id)
        }) else {
            break;
        };
        let id = record.snapshot.id;
        let token = CancellationToken::new();
        let (done_tx, done_rx) = oneshot::channel::<()>();
        to_spawn.push((
            SchedulableJob {
                id,
                title: record.snapshot.title.clone(),
                temp_dir: record.snapshot.temp_dir.clone(),
                mux_plan: record.snapshot.mux_plan.clone(),
                elapsed_secs: record.snapshot.elapsed_secs,
                request: record.request.clone(),
                token: token.clone(),
            },
            done_tx,
        ));
        guard
            .active_tokens
            .insert(id, JobControl { token, done_rx });
    }

    to_spawn
}

pub(super) fn spawn_scheduled_jobs(
    handle: &tokio::runtime::Handle,
    store: &SharedStore,
    batch: Vec<(SchedulableJob, oneshot::Sender<()>)>,
) {
    for (job, done_tx) in batch {
        let store = store.clone();
        handle.spawn(async move {
            run_download_job(job, done_tx, store).await;
        });
    }
}

pub(super) fn schedule_queued_jobs(handle: &tokio::runtime::Handle, store: &SharedStore) {
    let batch = {
        let mut guard = store.lock().unwrap();
        take_next_schedulable_jobs(&mut guard)
    };
    spawn_scheduled_jobs(handle, store, batch);
}
