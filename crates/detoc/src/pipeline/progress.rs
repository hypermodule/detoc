use std::path::Path;
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};

/*
================
Progress reporting
================
*/

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EOperationStage
{
    ReadingPackageHeaders,
    Packing { Total: usize },
    Unpacking { Total: usize },
    FinalizingContainer,
}

pub trait IProgressObserver: Sync + Send
{
    fn OnStage(&self, _Stage: EOperationStage) {}
    fn OnItemCompleted(&self) {}
    fn OnItemError(&self, _RelPath: &Path, _Error: &anyhow::Error) {}
    fn IsCancelled(&self) -> bool { false }
}

pub struct FNullProgressObserver;

impl IProgressObserver for FNullProgressObserver {}

/*
================
FOperationOutcome
================
*/

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FOperationOutcome
{
    pub Total: usize,
    pub Succeeded: usize,
    pub Failed: usize,
    pub bCancelled: bool,
}

/*
================
Parallel execution
================
*/

pub fn ParallelForEach<F, T>(bParallel: bool, Targets: &[T], Work: F)
where
    F: Fn(&T) + Sync + Send,
    T: Sync,
{
    if bParallel
    {
        Targets.par_iter().for_each(Work);
    }
    else
    {
        Targets.iter().for_each(Work);
    }
}
