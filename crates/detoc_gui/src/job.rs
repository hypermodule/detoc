use crate::pack_tab::ScannedDir;
use crate::tree::TreeRow;
use crate::unpack_tab::LoadedEnv;
use anyhow::{Error, Result};
use detoc::common::EEngineVersion;
use detoc::pipeline::{EOperationStage, FOperationOutcome, FUnpackTarget, IProgressObserver};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

pub enum JobResult {
    Scanned {
        dir: PathBuf,
        result: Result<(ScannedDir, Vec<TreeRow>)>,
    },
    Opened {
        path: PathBuf,
        version: EEngineVersion,
        result: Result<(LoadedEnv, Vec<TreeRow>)>,
    },
    TreeRebuilt(Result<(Vec<FUnpackTarget>, Vec<TreeRow>)>),
    Completed {
        operation: &'static str,
        destination: PathBuf,
        result: Result<FOperationOutcome>,
    },
}

pub struct JobProgress {
    pub stage: Mutex<(&'static str, Option<usize>)>,
    pub completed: AtomicUsize,
    pub cancellable: bool,
    pub cancel_requested: AtomicBool,
    pub errors: Mutex<Vec<String>>,
}

impl IProgressObserver for JobProgress {
    fn OnStage(&self, stage: EOperationStage) {
        let stage = match stage {
            EOperationStage::ReadingPackageHeaders => ("Reading asset headers...", None),
            EOperationStage::Packing { Total } => ("Packing assets...", Some(Total)),
            EOperationStage::Unpacking { Total } => ("Unpacking assets...", Some(Total)),
            EOperationStage::FinalizingContainer => ("Finalizing container...", None),
        };
        *self.stage.lock().expect("job stage lock poisoned") = stage;
        self.completed.store(0, Ordering::Relaxed);
    }

    fn OnItemCompleted(&self) {
        self.completed.fetch_add(1, Ordering::Relaxed);
    }

    fn OnItemError(&self, rel_path: &Path, error: &Error) {
        self.errors
            .lock()
            .expect("job error lock poisoned")
            .push(format!("{}: {error:#}", rel_path.display()));
    }

    fn IsCancelled(&self) -> bool {
        self.cancel_requested.load(Ordering::Relaxed)
    }
} // impl IProgressObserver for JobProgress

pub struct Job {
    pub progress: Arc<JobProgress>,
    pub thread: JoinHandle<JobResult>,
}

pub fn spawn_job(
    label: &'static str,
    cancellable: bool,
    work: impl FnOnce(&JobProgress) -> JobResult + Send + 'static,
) -> Job {
    let progress = Arc::new(JobProgress {
        stage: Mutex::new((label, None)),
        completed: AtomicUsize::new(0),
        cancellable,
        cancel_requested: AtomicBool::new(false),
        errors: Mutex::new(Vec::new()),
    });
    let thread_progress = Arc::clone(&progress);
    let thread = thread::spawn(move || work(&thread_progress));

    Job { progress, thread }
}
