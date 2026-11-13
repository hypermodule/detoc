use std::collections::VecDeque;
use std::fs::File;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use anyhow::Result;
use crate::io::BinaryReader;

/*
================
FilePool
================
*/

pub struct FilePool
{
    Inner: Arc<FilePoolInner>,
}

impl FilePool
{

pub fn New<P: Into<PathBuf>>(Path: P, MaxHandles: usize) -> Result<Self>
{
    let Path = Path.into();

    File::open(&Path)?; // Check that file can be opened

    let Inner = FilePoolInner
    {
        Path,
        State: Mutex::new(PoolState::default()),
        MaxHandles,
        Condvar: Condvar::new(),
    };

    Ok(Self { Inner: Arc::new(Inner) })
}

pub fn Acquire(&self) -> Result<PooledFileHandle>
{
    let mut State = self.Inner.State.lock().unwrap();

    loop
    {
        if let Some(Reader) = State.AvailableReaders.pop_front()
        {
            return Ok(PooledFileHandle { Reader: Some(Reader), Pool: self.Inner.clone() });
        }

        if State.ActiveCount < self.Inner.MaxHandles
        {
            let File = File::open(&self.Inner.Path)?;
            let Reader = BinaryReader::New(File)?;
            State.ActiveCount += 1;
            return Ok(PooledFileHandle { Reader: Some(Reader), Pool: self.Inner.clone() });
        }

        State = self.Inner.Condvar.wait(State).unwrap();
    }
}

} // impl FilePool

/*
================
PooledFileHandle
================
*/

pub struct PooledFileHandle
{
    Reader: Option<BinaryReader<File>>,
    Pool: Arc<FilePoolInner>,
}

impl PooledFileHandle
{

pub fn Reader(&mut self) -> &mut BinaryReader<File>
{
    self.Reader.as_mut().unwrap()
}

} // impl PooledFileHandle

impl Drop for PooledFileHandle
{

fn drop(&mut self)
{
    let mut State = self.Pool.State.lock().unwrap();
    State.AvailableReaders.push_back(self.Reader.take().unwrap());
    self.Pool.Condvar.notify_one();
}

} // impl Drop for PooledFileHandle

/*
================
FilePoolInner
================
*/

struct FilePoolInner
{
    Path: PathBuf,
    State: Mutex<PoolState>,
    MaxHandles: usize,
    Condvar: Condvar,
}

/*
================
PoolState
================
*/

#[derive(Default)]
struct PoolState
{
    AvailableReaders: VecDeque<BinaryReader<File>>,
    ActiveCount: usize,
}
