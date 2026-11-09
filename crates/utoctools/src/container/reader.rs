use std::collections::HashMap;
use std::path::Path;
use anyhow::{Context, Result};
use crate::container::{FIoContainerHeader, FilePool};
use crate::io::AesKey;
use crate::toc::FIoStoreTocResource;
use crate::types::{FGuid, FIoChunkId};

/*
================
FIoStoreContainer
================
*/

pub struct FIoStoreContainer
{
    pub Name: String,
    pub Toc: FIoStoreTocResource,
    pub Cas: FilePool,
    pub ContainerHeader: Option<FIoContainerHeader>,
}

impl FIoStoreContainer
{

pub fn Open<P: AsRef<Path>>(TocPath: P, AesKeys: &HashMap<FGuid, AesKey>) -> Result<Self>
{
    let TocPath = TocPath.as_ref();

    let Name = TocPath
        .file_stem()
        .context("Failed to get container name")?
        .to_string_lossy()
        .into_owned();

    let Toc = FIoStoreTocResource::ReadFromFile(&TocPath, AesKeys)?;

    let Cas = FilePool::New(TocPath.with_extension("ucas"), rayon::max_num_threads())?;

    let HeaderChunkId = FIoChunkId::FromContainerId(Toc.ContainerId);
    let ContainerHeader = match Toc.ChunkIdMap.get(&HeaderChunkId)
    {
        Some(&EntryIndex) =>
        {
            let Data = Toc.ReadChunk(Cas.Acquire()?.Reader(), EntryIndex)?;
            let Header = FIoContainerHeader::FromBytes(&Data).context("Failed to parse container header")?;
            Some(Header)
        }
        None => None,
    };

    Ok(Self { Name, Toc, Cas, ContainerHeader })
}

} // impl FIoStoreContainer
